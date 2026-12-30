//! The formal scene: IR → meta-lang source with a line-level source map, then
//! the meta-lang compiler (in-process) proves the decision tables, state
//! machines, laws and embedded checks. Its diagnostics are mapped back to the
//! Markdown lines and to the labels the author wrote.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use meta_lang::diag::{Severity as MSeverity, Source};

use crate::diag::{Diagnostic, Lang, Severity};
use crate::extract::{constraint, mentions_model, refers_to_model, Sentence};
use crate::ident;
use crate::ir::*;
use crate::lexicon::Strength;

#[derive(Clone, Debug, PartialEq)]
pub enum Owner {
    Header,
    Type(usize),
    Requirement(usize),
    Decision {
        index: usize,
        row: Option<usize>,
    },
    Machine {
        index: usize,
        state: Option<usize>,
        transition: Option<usize>,
    },
    Embedded(usize),
    Constraint(String),
}

#[derive(Clone, Debug)]
pub struct Loc {
    pub md_line: usize,
    pub owner: Owner,
}

#[derive(Clone, Debug, Default)]
pub struct Generated {
    pub text: String,
    /// One entry per generated line (index = meta line - 1).
    pub map: Vec<Loc>,
}

struct Emitter {
    out: Generated,
    indent: usize,
}

impl Emitter {
    fn line(&mut self, text: &str, md_line: usize, owner: Owner) {
        for (i, l) in text.split('\n').enumerate() {
            if l.is_empty() && i > 0 {
                continue;
            }
            if l.is_empty() {
                self.out.text.push('\n');
            } else {
                self.out.text.push_str(&"  ".repeat(self.indent));
                self.out.text.push_str(l);
                self.out.text.push('\n');
            }
            self.out.map.push(Loc { md_line, owner: owner.clone() });
        }
    }

    fn blank(&mut self) {
        if !self.out.text.ends_with("\n\n") && !self.out.text.is_empty() {
            self.out.text.push('\n');
            self.out.map.push(Loc {
                md_line: 0,
                owner: Owner::Header,
            });
        }
    }
}

pub fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => {}
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

pub(crate) fn pattern(p: &Pattern) -> String {
    match p {
        Pattern::Any => "_".into(),
        Pattern::Int { value } => value.to_string(),
        Pattern::Bool { value } => value.to_string(),
        Pattern::Enum { ident, .. } => ident.clone(),
        Pattern::Str { value } => quote(value),
        Pattern::Range { min, max } => match (min, max) {
            (Some(a), Some(b)) if a == b => a.to_string(),
            (Some(a), Some(b)) => format!("{a}..={b}"),
            (Some(a), None) => format!(">= {a}"),
            (None, Some(b)) => format!("<= {b}"),
            (None, None) => "_".into(),
        },
        Pattern::Alt { of } => of.iter().map(pattern).collect::<Vec<_>>().join(", "),
        Pattern::Expr { source } => source.clone(),
    }
}

fn first_sentence(s: &str, n: usize) -> String {
    let first = crate::text::sentences(s).first().map(|x| x.1.to_string()).unwrap_or_default();
    let t = crate::text::squash(&first);
    if t.chars().count() > n {
        format!("{}…", t.chars().take(n).collect::<String>())
    } else {
        t
    }
}

/// Which requirement-level obligations a requirement gets in the gate.
fn req_traces(spec: &Spec, r: &Requirement) -> Vec<String> {
    let mut v = r.traces.clone();
    for t in &spec.meta.trace {
        if !v.contains(t) {
            v.push(t.clone());
        }
    }
    v
}

fn decision_emittable(d: &Decision) -> bool {
    !matches!(d.verdict.as_ref().map(|v| &v.status), Some(VerdictStatus::Skipped))
}

fn machine_emittable(m: &Machine) -> bool {
    m.initial.is_some() && !m.states.is_empty()
}

fn emit_decision(e: &mut Emitter, d: &Decision, index: usize, binds: &[String]) {
    for (k, out) in d.outputs.iter().enumerate() {
        let name = if d.outputs.len() == 1 {
            d.ident.clone()
        } else {
            format!("{}_{}", d.ident, out.ident)
        };
        let owner = Owner::Decision { index, row: None };
        let params: Vec<String> = d.inputs.iter().map(|c| format!("{}: {}", c.ident, c.ty)).collect();
        e.line(&format!("// {} — {}:{}", d.name, "table", d.line), d.line, owner.clone());
        e.line(&format!("decision {name}({}) -> {} {{", params.join(", "), out.ty), d.line, owner.clone());
        e.indent += 1;
        e.line(
            &format!(
                "doc {}",
                quote(&if d.outputs.len() == 1 {
                    d.name.clone()
                } else {
                    format!("{} — {}", d.name, out.label)
                })
            ),
            d.line,
            owner.clone(),
        );
        if d.policy == "first_match" {
            e.line("policy first_match", d.line, owner.clone());
        }
        let header: Vec<String> = d.inputs.iter().map(|c| c.ident.clone()).collect();
        e.line(&format!("| {} | -> | {} |", header.join(" | "), out.ident), d.line, owner.clone());
        for (ri, row) in d.rows.iter().enumerate() {
            if row.inputs.len() != d.inputs.len() || row.outputs.len() != d.outputs.len() {
                continue;
            }
            let cells: Vec<String> = row.inputs.iter().map(|c| pattern(&c.pattern)).collect();
            e.line(
                &format!("| {} | -> | {} |", cells.join(" | "), pattern(&row.outputs[k].pattern)),
                row.line,
                Owner::Decision { index, row: Some(ri) },
            );
        }
        // Conformance against the implementation needs one output per decision.
        if d.outputs.len() == 1 {
            for b in binds {
                e.line(&format!("bind {b}"), d.line, owner.clone());
            }
        }
        e.indent -= 1;
        e.line("}", d.line, owner);
    }
}

/// The meta-lang actions of a machine and the transitions each one stands for.
/// One action per event; an event with several targets from one state (guarded)
/// is split into one action per transition.
pub(crate) fn machine_actions(m: &Machine) -> Vec<(String, Vec<usize>)> {
    let mut events: Vec<&str> = Vec::new();
    for t in &m.transitions {
        if !events.contains(&t.event_ident.as_str()) {
            events.push(&t.event_ident);
        }
    }
    let mut out = Vec::new();
    for ev in events {
        let rows: Vec<usize> = (0..m.transitions.len()).filter(|&i| m.transitions[i].event_ident == ev).collect();
        let froms: HashSet<&str> = rows.iter().map(|&i| m.transitions[i].from.as_str()).collect();
        if froms.len() == rows.len() {
            out.push((ev.to_string(), rows));
        } else {
            out.extend(rows.into_iter().enumerate().map(|(k, i)| (format!("{ev}_{}", k + 1), vec![i])));
        }
    }
    out
}

fn emit_machine(e: &mut Emitter, m: &Machine, index: usize, binds: &[String]) {
    let owner = |state: Option<usize>, transition: Option<usize>| Owner::Machine { index, state, transition };
    e.line(&format!("// {} — {}:{}", m.name, m.source, m.line), m.line, owner(None, None));
    e.line(&format!("machine {} {{", m.ident), m.line, owner(None, None));
    e.indent += 1;
    e.line(&format!("doc {}", quote(&m.name)), m.line, owner(None, None));
    e.line(&format!("state {{ status: {} }}", m.state_type), m.line, owner(None, None));
    let init_line = m.initial_line.unwrap_or(m.line);
    e.line(
        &format!("init {{ status: {} }}", m.initial.clone().unwrap_or_default()),
        init_line,
        owner(None, None),
    );
    if !m.terminal.is_empty() {
        e.line(&format!("terminal {{ status in [{}] }}", m.terminal.join(", ")), m.line, owner(None, None));
    }
    for (si, s) in m.states.iter().enumerate() {
        if Some(&s.ident) == m.initial.as_ref() {
            continue;
        }
        let line = m
            .transitions
            .iter()
            .find(|t| t.to == s.ident || t.from == s.ident)
            .map(|t| t.line)
            .unwrap_or(m.line);
        e.line(&format!("reachable Reach_{} {{ status == {} }}", s.ident, s.ident), line, owner(Some(si), None));
    }
    for (name, rows) in machine_actions(m) {
        let g: Vec<&Transition> = rows.iter().map(|&i| &m.transitions[i]).collect();
        let (ti, t0) = (rows[0], g[0]);
        let line = t0.line;
        let fs: Vec<&str> = g.iter().map(|t| t.from.as_str()).collect();
        let guard = if fs.len() == 1 {
            format!("status == {}", fs[0])
        } else {
            format!("status in [{}]", fs.join(", "))
        };
        let targets: HashSet<&str> = g.iter().map(|t| t.to.as_str()).collect();
        let step = if targets.len() == 1 {
            format!("status = {}", t0.to)
        } else {
            let arms: Vec<String> = g.iter().map(|t| format!("{} => {}", t.from, t.to)).collect();
            format!("status = match status {{ {}, _ => status }}", arms.join(", "))
        };
        let comment = match &t0.guard {
            Some(gd) if g.len() == 1 => format!("  // {}: {gd}", t0.event),
            _ => format!("  // {}", t0.event),
        };
        e.line(&format!("fair action {name}() {{{comment}"), line, owner(None, Some(ti)));
        e.indent += 1;
        e.line(&format!("require {guard}"), line, owner(None, Some(ti)));
        e.line(&format!("step {{ {step} }}"), line, owner(None, Some(ti)));
        e.indent -= 1;
        e.line("}", line, owner(None, Some(ti)));
    }
    let depth = m.states.len() + 2;
    e.line(&format!("verify {{ depth {depth}  deadlocks true }}"), m.line, owner(None, None));
    for b in binds {
        e.line(&format!("bind {b}"), m.line, owner(None, None));
    }
    e.indent -= 1;
    e.line("}", m.line, owner(None, None));
}

fn emit_embedded(e: &mut Emitter, emb: &Embedded, index: usize) {
    for (k, l) in emb.source.lines().enumerate() {
        let md = if emb.kind == "block" { emb.line + k } else { emb.line };
        e.line(l, md, Owner::Embedded(index));
    }
}

/// Integer constraint groups that can become refinement types.
fn constraint_types(spec: &Spec) -> Vec<(String, String, Option<i64>, Option<i64>, usize)> {
    let mut groups: BTreeMap<&str, Vec<&Constraint>> = BTreeMap::new();
    for c in &spec.constraints {
        groups.entry(c.key.as_str()).or_default().push(c);
    }
    let mut out = Vec::new();
    let mut taken = HashSet::new();
    for (key, cs) in groups {
        // Skip groups with a native contradiction (reported as RB0701).
        if cs.iter().enumerate().any(|(i, a)| cs.iter().skip(i + 1).any(|b| constraint::conflicts(a, b))) {
            continue;
        }
        let mut lo: Option<i64> = None;
        let mut hi: Option<i64> = None;
        let mut ok = true;
        for c in &cs {
            let (l, u) = constraint::canonical(c);
            for (b, is_lo) in [(l, true), (u, false)] {
                if let Some(b) = b {
                    if b.value.fract() != 0.0 || b.value.abs() > 1e15 {
                        ok = false;
                        continue;
                    }
                    let v = b.value as i64;
                    if is_lo {
                        let v = if b.inclusive { v } else { v + 1 };
                        lo = Some(lo.map_or(v, |x| x.max(v)));
                    } else {
                        let v = if b.inclusive { v } else { v - 1 };
                        hi = Some(hi.map_or(v, |x| x.min(v)));
                    }
                }
            }
        }
        if !ok || (lo.is_none() && hi.is_none()) {
            continue;
        }
        let subject = &cs[0].subject;
        let fam = cs[0].unit.as_deref().map(|u| constraint::unit_family(u).0).unwrap_or_default();
        let base = crate::text::pascal_case(subject)
            .map(|p| format!("{p}{}", crate::text::pascal_case(&fam).unwrap_or_default()))
            .unwrap_or_else(|| format!("Bound{}", out.len() + 1));
        let mut name = base.clone();
        let mut n = 2;
        while !taken.insert(name.clone()) {
            name = format!("{base}{n}");
            n += 1;
        }
        let _ = key;
        out.push((
            name,
            format!("{subject}{}", cs[0].unit.as_deref().map(|u| format!(" [{u}]")).unwrap_or_default()),
            lo,
            hi,
            cs[0].line,
        ));
    }
    out
}

pub fn generate(spec: &Spec) -> Generated {
    let mut e = Emitter {
        out: Generated::default(),
        indent: 0,
    };
    let src_name = Path::new(&spec.source.path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("spec.md")
        .to_string();
    e.line(
        &format!(
            "// Generated by rubicon {} from {src_name} — edit the Markdown, then run `rubicon build`.",
            env!("CARGO_PKG_VERSION")
        ),
        0,
        Owner::Header,
    );
    e.line(&format!("// source-sha256: {}", spec.source.sha256), 0, Owner::Header);
    e.blank();

    // Top-level types: declared, inferred from tables, and machine state enums.
    let mut used_types: HashSet<&str> = HashSet::new();
    for d in spec.decisions.iter().filter(|d| decision_emittable(d)) {
        for c in d.inputs.iter().chain(d.outputs.iter()) {
            used_types.insert(c.ty.as_str());
        }
    }
    for m in spec.machines.iter().filter(|m| machine_emittable(m)) {
        used_types.insert(m.state_type.as_str());
    }
    for (i, t) in spec.types.iter().enumerate() {
        if t.origin != Origin::Declared && !used_types.contains(t.ident.as_str()) {
            continue;
        }
        let owner = Owner::Type(i);
        match &t.kind {
            TypeKind::Enum { variants } if variants.len() >= 2 => {
                let names: Vec<&str> = variants.iter().map(|v| v.ident.as_str()).collect();
                let labels: Vec<String> = variants
                    .iter()
                    .filter(|v| v.label != v.ident)
                    .map(|v| format!("{} = {}", v.ident, v.label))
                    .collect();
                if !labels.is_empty() || t.name != t.ident {
                    e.line(
                        &format!(
                            "// {}{}",
                            t.name,
                            if labels.is_empty() {
                                String::new()
                            } else {
                                format!(": {}", labels.join(", "))
                            }
                        ),
                        t.line,
                        owner.clone(),
                    );
                }
                e.line(&format!("type {} = {}", t.ident, names.join(" | ")), t.line, owner);
            }
            TypeKind::Enum { variants } => {
                // A one-variant enum is not valid meta-lang; a refinement of Int is not
                // meaningful either. Keep it as a comment.
                e.line(
                    &format!(
                        "// type {} has a single value: {}",
                        t.ident,
                        variants.iter().map(|v| v.label.as_str()).collect::<Vec<_>>().join(", ")
                    ),
                    t.line,
                    owner,
                );
            }
            TypeKind::Int { min, max } => {
                let expr = match (min, max) {
                    (Some(a), Some(b)) => format!("Int where self >= {a} and self <= {b}"),
                    (Some(a), None) => format!("Int where self >= {a}"),
                    (None, Some(b)) => format!("Int where self <= {b}"),
                    (None, None) => "Int".into(),
                };
                e.line(&format!("type {} = {expr}", t.ident), t.line, owner);
            }
            TypeKind::Bool => e.line(&format!("type {} = Bool", t.ident), t.line, owner),
        }
    }
    let cts = constraint_types(spec);
    if !cts.is_empty() {
        e.blank();
        e.line("// Numeric constraints stated in the prose (each must be satisfiable).", 0, Owner::Header);
        for (name, subject, lo, hi, line) in &cts {
            let expr = match (lo, hi) {
                (Some(a), Some(b)) => format!("Int where self >= {a} and self <= {b}"),
                (Some(a), None) => format!("Int where self >= {a}"),
                (None, Some(b)) => format!("Int where self <= {b}"),
                (None, None) => unreachable!(),
            };
            e.line(&format!("type {name} = {expr}  // {subject}"), *line, Owner::Constraint(name.clone()));
        }
    }
    for (i, emb) in spec.embedded.iter().enumerate() {
        if emb.scope == EmbeddedScope::Top {
            e.blank();
            emit_embedded(&mut e, emb, i);
        }
    }
    e.blank();
    e.line(&format!("spec {} {{", spec.meta.name), 0, Owner::Header);
    e.indent += 1;
    e.line(&format!("tier {}", spec.meta.tier), 0, Owner::Header);
    let mut protect = vec![src_name.clone()];
    protect.extend(spec.meta.protect.iter().cloned());
    e.line(
        &format!("protect {}", protect.iter().map(|p| quote(p)).collect::<Vec<_>>().join(", ")),
        0,
        Owner::Header,
    );
    for (i, emb) in spec.embedded.iter().enumerate() {
        if emb.scope == EmbeddedScope::Spec {
            e.blank();
            emit_embedded(&mut e, emb, i);
        }
    }
    let mut placed_d: HashSet<usize> = HashSet::new();
    let mut placed_m: HashSet<usize> = HashSet::new();
    let mut unverified: Vec<&Requirement> = Vec::new();
    for (ri, r) in spec.requirements.iter().enumerate() {
        let traces = req_traces(spec, r);
        let checks: Vec<usize> = spec
            .embedded
            .iter()
            .enumerate()
            .filter(|(_, x)| x.scope == EmbeddedScope::Requirement && x.requirement.as_deref() == Some(&r.id))
            .map(|(i, _)| i)
            .collect();
        let ds: Vec<usize> = r.decisions.iter().copied().filter(|&i| decision_emittable(&spec.decisions[i])).collect();
        let ms: Vec<usize> = r.machines.iter().copied().filter(|&i| machine_emittable(&spec.machines[i])).collect();
        if traces.is_empty() && checks.is_empty() && ds.is_empty() && ms.is_empty() {
            unverified.push(r);
            continue;
        }
        let owner = Owner::Requirement(ri);
        let title = r.title.clone().unwrap_or_else(|| first_sentence(&r.text, 80));
        e.blank();
        e.line(&format!("req {} {} {{", ident::sanitize_req_id(&r.id), quote(&title)), r.line, owner.clone());
        e.indent += 1;
        let mut doc = r.text.clone();
        for why in &r.rationale {
            doc.push_str("\n\n");
            doc.push_str(why);
        }
        if !doc.trim().is_empty() {
            e.line(&format!("doc {}", quote(doc.trim())), r.line, owner.clone());
        }
        for t in &traces {
            e.line(&format!("trace {}", quote(t)), r.line, owner.clone());
        }
        for i in checks {
            emit_embedded(&mut e, &spec.embedded[i], i);
            if let Some(h) = r.hints.first() {
                let last = spec.embedded[i].source.trim_end();
                // A hint applies to a check, not to a formal model.
                if !spec.embedded[i].formal && !last.ends_with('}') && !last.contains("hint ") {
                    e.line(&format!("  hint {}", quote(h)), spec.embedded[i].line, Owner::Embedded(i));
                }
            }
        }
        // `Bind:` answers for the requirement's table, or for its state machine
        // when there is no table it could answer for.
        let bound_table = ds.iter().any(|&i| spec.decisions[i].outputs.len() == 1);
        for i in ds {
            emit_decision(&mut e, &spec.decisions[i], i, &r.binds);
            placed_d.insert(i);
        }
        for i in ms {
            emit_machine(&mut e, &spec.machines[i], i, if bound_table { &[] } else { &r.binds });
            placed_m.insert(i);
        }
        e.indent -= 1;
        e.line("}", r.end_line, owner);
    }
    for (i, d) in spec.decisions.iter().enumerate() {
        if !placed_d.contains(&i) && decision_emittable(d) {
            e.blank();
            emit_decision(&mut e, d, i, &[]);
        }
    }
    for (i, m) in spec.machines.iter().enumerate() {
        if !placed_m.contains(&i) && machine_emittable(m) {
            e.blank();
            emit_machine(&mut e, m, i, &[]);
        }
    }
    // Decided by `rubicon check` against a model above; there is nothing to run.
    let (decided, unverified): (Vec<&Requirement>, Vec<&Requirement>) = unverified.into_iter().partition(|r| r.verification == Verification::Proved);
    if !decided.is_empty() {
        e.blank();
        e.line("// Requirements proved against the models in this spec:", 0, Owner::Header);
        for r in decided {
            e.line(
                &format!(
                    "//   {} [{}] {}",
                    r.id,
                    crate::extract::strength_label(r.strength),
                    first_sentence(if r.text.is_empty() { r.title.as_deref().unwrap_or("") } else { &r.text }, 60)
                ),
                r.line,
                Owner::Requirement(spec.requirements.iter().position(|x| x.id == r.id).unwrap_or(0)),
            );
        }
    }
    if !unverified.is_empty() {
        e.blank();
        e.line("// Requirements with no deterministic check yet (not gated):", 0, Owner::Header);
        for r in unverified {
            e.line(
                &format!(
                    "//   {} [{}] {}",
                    r.id,
                    crate::extract::strength_label(r.strength),
                    first_sentence(if r.text.is_empty() { r.title.as_deref().unwrap_or("") } else { &r.text }, 60)
                ),
                r.line,
                Owner::Requirement(spec.requirements.iter().position(|x| x.id == r.id).unwrap_or(0)),
            );
        }
    }
    e.indent -= 1;
    e.line("}", 0, Owner::Header);
    e.out
}

/// Graph analysis of a state machine: every unreachable state and every dead
/// end at once (meta-lang stops at the first counterexample per machine).
fn machine_graph(m: &Machine, lang: Lang) -> Vec<Diagnostic> {
    let Some(init) = &m.initial else { return Vec::new() };
    let mut seen: Vec<&str> = vec![init.as_str()];
    let mut queue = vec![init.as_str()];
    while let Some(s) = queue.pop() {
        for t in m.transitions.iter().filter(|t| t.from == s) {
            if !seen.contains(&t.to.as_str()) {
                seen.push(&t.to);
                queue.push(&t.to);
            }
        }
    }
    let label = |id: &str| {
        m.states
            .iter()
            .find(|v| v.ident == id)
            .map(|v| v.label.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let mut out = Vec::new();
    for v in &m.states {
        let mention = m
            .transitions
            .iter()
            .find(|t| t.from == v.ident || t.to == v.ident)
            .map(|t| t.line)
            .unwrap_or(m.line);
        if !seen.contains(&v.ident.as_str()) {
            out.push(
                Diagnostic::error(
                    "RB0602",
                    mention,
                    format!(
                        "{} `{}` ({})",
                        lang.t("state can never be reached:", "到達できない状態があります:"),
                        v.label,
                        m.name
                    ),
                )
                .req(m.requirement.as_deref())
                .help(lang.t(
                    "add a transition into it, or remove the state",
                    "この状態へ入る遷移を追加するか、状態を削除してください",
                )),
            );
            continue;
        }
        let leaves = m.transitions.iter().any(|t| t.from == v.ident);
        if !leaves && !m.terminal.contains(&v.ident) {
            let entered = m.transitions.iter().find(|t| t.to == v.ident).map(|t| t.line).unwrap_or(m.line);
            // Shortest path from the initial state, as a witness.
            let mut prev: HashMap<&str, (&str, &str)> = HashMap::new();
            let mut q = std::collections::VecDeque::from([init.as_str()]);
            let mut visited: HashSet<&str> = HashSet::from([init.as_str()]);
            while let Some(s) = q.pop_front() {
                for t in m.transitions.iter().filter(|t| t.from == s) {
                    if visited.insert(&t.to) {
                        prev.insert(&t.to, (s, &t.event));
                        q.push_back(&t.to);
                    }
                }
            }
            let mut path = vec![label(&v.ident)];
            let mut cur = v.ident.as_str();
            while let Some((p, ev)) = prev.get(cur) {
                path.push(format!("{} --{ev}-->", label(p)));
                cur = p;
            }
            path.reverse();
            out.push(
                Diagnostic::error(
                    "RB0603",
                    entered,
                    format!(
                        "{} `{}` ({})",
                        lang.t(
                            "dead end: no transition leaves this state and it is not terminal:",
                            "行き止まり: この状態から出る遷移がなく、終了状態でもありません:"
                        ),
                        v.label,
                        m.name
                    ),
                )
                .req(m.requirement.as_deref())
                .note_line(format!("{}: {}", lang.t("path", "経路"), path.join(" ")))
                .help(lang.t(
                    "add an outgoing transition, or declare it terminal (`Terminal: <state>`)",
                    "出ていく遷移を追加するか、終了状態として宣言してください（`終了状態: <状態>`）",
                )),
            );
        }
    }
    out
}

/// Labels for identifiers, so counterexamples read in the author's words.
fn label_map(spec: &Spec) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for t in &spec.types {
        if let TypeKind::Enum { variants } = &t.kind {
            for v in variants {
                if v.label != v.ident {
                    m.insert(v.ident.clone(), v.label.clone());
                }
            }
        }
    }
    for d in &spec.decisions {
        for c in d.inputs.iter().chain(d.outputs.iter()) {
            if c.label != c.ident {
                m.entry(c.ident.clone()).or_insert_with(|| c.label.clone());
            }
        }
    }
    for mm in &spec.machines {
        for t in &mm.transitions {
            if t.event != t.event_ident {
                m.entry(t.event_ident.clone()).or_insert_with(|| t.event.clone());
            }
        }
    }
    m
}

/// Japanese for the fixed phrases of meta-lang's proof notes.
fn localize(s: &str, lang: Lang) -> String {
    if lang != Lang::Ja {
        return s.to_string();
    }
    const T: &[(&str, &str)] = &[
        ("uncovered input:", "どの行にも当てはまらない入力:"),
        ("ambiguous witness:", "2つの行に当てはまる入力:"),
        ("first matched here (produces", "最初に一致する行 (結果"),
        ("first matched here", "最初に一致する行"),
        ("counterexample trace", "反例の経路"),
        ("shortest path", "最短"),
        ("transition(s)", "遷移"),
        ("this row is never reached:", "この行は決して適用されません:"),
        ("shadowed by", "先に一致する行:"),
    ];
    let mut out = s.to_string();
    for (en, ja) in T {
        out = out.replace(en, ja);
    }
    out
}

fn relabel(s: &str, labels: &HashMap<String, String>) -> String {
    let re = regex::Regex::new(r"[A-Za-z_][A-Za-z0-9_]*").unwrap();
    re.replace_all(s, |c: &regex::Captures| {
        let w = &c[0];
        labels.get(w).cloned().unwrap_or_else(|| w.to_string())
    })
    .into_owned()
}

pub struct FormalResult {
    pub generated: Generated,
    pub diags: Vec<Diagnostic>,
    pub compiled: bool,
    pub gate: Option<meta_lang::ir::Gate>,
}

/// Compile the generated meta-lang in-process and map every diagnostic back.
pub fn verify(spec: &mut Spec, base_dir: &Path, lang: Lang) -> FormalResult {
    let generated = generate(spec);
    let src = Source::new(format!("{}.meta", spec.meta.name), generated.text.clone());
    let compiled = meta_lang::compile::compile_with_dir(&src, Some(base_dir));
    let labels = label_map(spec);
    let mut out = Vec::new();
    // Complete programs embedded in the document compile on their own.
    for emb in spec.embedded.iter().filter(|e| e.scope == EmbeddedScope::Program) {
        let psrc = Source::new("embedded.meta", emb.source.clone());
        let pc = meta_lang::compile::compile_with_dir(&psrc, Some(base_dir));
        for md in &pc.diagnostics {
            let (l, c) = psrc.line_col(md.span.start);
            let sev = match md.severity {
                MSeverity::Error => Severity::Error,
                MSeverity::Warning => Severity::Warning,
            };
            let mut d = Diagnostic::new(
                if sev == Severity::Error { "RB0901" } else { "RB0902" },
                sev,
                emb.line + l - 1,
                format!("meta-lang {}: {}", md.code, md.message),
            )
            .req(emb.requirement.as_deref());
            d.col = c;
            d.notes.extend(md.notes.iter().cloned());
            if let Some(h) = &md.help {
                d = d.help(h.clone());
            }
            out.push(d);
        }
    }
    let mut failed_d: HashSet<usize> = HashSet::new();
    let mut failed_m: HashSet<usize> = HashSet::new();
    let mut native_m: HashSet<usize> = HashSet::new();
    for (i, m) in spec.machines.iter().enumerate() {
        let found = machine_graph(m, lang);
        if !found.is_empty() {
            native_m.insert(i);
            failed_m.insert(i);
            out.extend(found);
        }
    }
    for md in &compiled.diagnostics {
        if let Some(Loc {
            owner: Owner::Machine { index, .. },
            ..
        }) = {
            let (l, _) = src.line_col(md.span.start);
            generated.map.get(l.saturating_sub(1))
        } {
            if native_m.contains(index) && matches!(md.code, "E0535" | "E0541" | "E0536") {
                continue;
            }
        }
        let (mline, mcol) = src.line_col(md.span.start);
        let origin = generated.map.get(mline.saturating_sub(1)).cloned().unwrap_or(Loc {
            md_line: 0,
            owner: Owner::Header,
        });
        let sev = match md.severity {
            MSeverity::Error => Severity::Error,
            MSeverity::Warning => Severity::Warning,
        };
        let notes: Vec<String> = md.notes.iter().map(|n| localize(&relabel(n, &labels), lang)).collect();
        let secondary_line = md.secondary.as_ref().map(|(sp, l)| {
            let (sl, _) = src.line_col(sp.start);
            (
                generated.map.get(sl.saturating_sub(1)).map(|o| o.md_line).unwrap_or(0),
                localize(&relabel(l, &labels), lang),
            )
        });
        let mut d = match (&origin.owner, md.code) {
            (Owner::Decision { index, .. }, code @ ("E0510" | "E0511" | "E0512" | "E0513")) => {
                failed_d.insert(*index);
                let dec = &spec.decisions[*index];
                let (rb, en, ja) = match code {
                    "E0510" => (
                        "RB0501",
                        "decision table does not cover every input:",
                        "判定表がすべての入力を網羅していません:",
                    ),
                    "E0511" => (
                        "RB0502",
                        "decision table rows overlap with different outcomes:",
                        "判定表の行が重なり、結果が食い違っています:",
                    ),
                    "E0512" => ("RB0503", "decision table row can never apply:", "判定表に決して適用されない行があります:"),
                    _ => ("RB0504", "decision table output is outside its type:", "判定表の出力が型の範囲外です:"),
                };
                let line = if code == "E0510" { dec.line } else { origin.md_line };
                let mut d = Diagnostic::new(rb, sev, line, format!("{} `{}`", lang.t(en, ja), dec.name)).req(dec.requirement.as_deref());
                if code == "E0510" {
                    d = d.help(lang.t(
                        "add a row for the missing case, or a final catch-all row (`-` in every input column)",
                        "漏れているケースの行を追加するか、全入力列が `-` の最終行を追加してください",
                    ));
                } else if code == "E0511" {
                    d = d.help(lang.t(
                        "make the rows disjoint, or say that the first matching row wins (`Policy: first match`)",
                        "行の条件が重ならないようにするか、上の行を優先することを明記してください（`評価順: 上から` / `Policy: first match`）",
                    ));
                }
                if let Some((l, lab)) = secondary_line {
                    if l > 0 {
                        d = d.related(l, lab);
                    }
                }
                d
            }
            (Owner::Machine { index, state, transition }, code @ ("E0535" | "E0541" | "E0536")) => {
                failed_m.insert(*index);
                let m = &spec.machines[*index];
                match code {
                    "E0541" => {
                        let s = state.map(|s| m.states[s].label.clone()).unwrap_or_default();
                        Diagnostic::error(
                            "RB0602",
                            origin.md_line,
                            format!("{} `{s}` ({})", lang.t("state can never be reached:", "到達できない状態があります:"), m.name),
                        )
                        .req(m.requirement.as_deref())
                        .help(lang.t(
                            "add a transition into it, or remove the state",
                            "この状態へ入る遷移を追加するか、状態を削除してください",
                        ))
                    }
                    "E0536" => {
                        let t = transition.map(|t| m.transitions[t].event.clone()).unwrap_or_default();
                        // Only an unreachable source state disables a table transition.
                        Diagnostic::error(
                            "RB0602",
                            origin.md_line,
                            format!("{} `{t}` ({})", lang.t("transition can never fire:", "決して発火しない遷移があります:"), m.name),
                        )
                        .req(m.requirement.as_deref())
                        .help(lang.t("its source state is unreachable", "遷移元の状態に到達できません"))
                    }
                    _ => {
                        // Name the stuck state from the counterexample.
                        let joined = notes.join("\n");
                        let stuck = joined
                            .rfind("status:")
                            .map(|p| joined[p + 7..].split('}').next().unwrap_or("").trim().to_string())
                            .map(|s| m.states.iter().find(|v| v.ident == s).map(|v| v.label.clone()).unwrap_or(s))
                            .unwrap_or_default();
                        let line = m
                            .states
                            .iter()
                            .find(|v| v.label == stuck)
                            .and_then(|v| m.transitions.iter().find(|t| t.to == v.ident).map(|t| t.line))
                            .unwrap_or(m.line);
                        Diagnostic::error(
                            "RB0603",
                            line,
                            format!(
                                "{} `{stuck}` ({})",
                                lang.t(
                                    "dead end: no transition leaves this state and it is not terminal:",
                                    "行き止まり: この状態から出る遷移がなく、終了状態でもありません:"
                                ),
                                m.name
                            ),
                        )
                        .req(m.requirement.as_deref())
                        .help(lang.t(
                            "add an outgoing transition, or declare it terminal (`Terminal: <state>`)",
                            "出ていく遷移を追加するか、終了状態として宣言してください（`終了状態: <状態>`）",
                        ))
                    }
                }
            }
            (Owner::Constraint(name), "E0505") => Diagnostic::error(
                "RB0701",
                origin.md_line,
                format!("{} `{name}`", lang.t("numeric constraints admit no value:", "数値制約を満たす値がありません:")),
            ),
            (Owner::Embedded(i), _) => {
                let emb = &spec.embedded[*i];
                let mut d = Diagnostic::new(
                    if sev == Severity::Error { "RB0901" } else { "RB0902" },
                    sev,
                    origin.md_line,
                    format!("meta-lang {}: {}", md.code, md.message),
                )
                .req(emb.requirement.as_deref());
                if emb.kind == "inline" {
                    d.notes.push(format!("`{}`", emb.source));
                } else {
                    // Column inside the code block is the meta column.
                    d.col = mcol;
                }
                if let Some(h) = &md.help {
                    d = d.help(h.clone());
                }
                d
            }
            _ => {
                let mut d = Diagnostic::new(
                    if sev == Severity::Error { "RB0903" } else { "RB0902" },
                    sev,
                    origin.md_line.max(1),
                    format!("meta-lang {}: {}", md.code, relabel(&md.message, &labels)),
                );
                if let Some(h) = &md.help {
                    d = d.help(relabel(h, &labels));
                }
                d
            }
        };
        for n in notes {
            if !d.notes.contains(&n) {
                d.notes.push(n);
            }
        }
        if let Some(l) = &md.label {
            if d.label.is_none() && matches!(origin.owner, Owner::Decision { .. } | Owner::Embedded(_)) {
                d.label = Some(relabel(l, &labels));
            }
        }
        out.push(d);
    }
    // Verdicts.
    let cert = compiled.gate.as_ref().map(|g| &g.proof);
    for (i, d) in spec.decisions.iter_mut().enumerate() {
        if !decision_emittable(d) {
            continue;
        }
        if failed_d.contains(&i) {
            d.verdict = Some(Verdict {
                status: VerdictStatus::Failed,
                detail: None,
            });
        } else if let Some(c) = cert {
            let names: Vec<String> = if d.outputs.len() == 1 {
                vec![d.ident.clone()]
            } else {
                d.outputs.iter().map(|o| format!("{}_{}", d.ident, o.ident)).collect()
            };
            let vs: Vec<_> = c.decisions.iter().filter(|v| names.contains(&v.name)).collect();
            if !vs.is_empty() {
                let exhaustive = vs.iter().all(|v| v.exhaustive);
                d.verdict = Some(Verdict {
                    status: if exhaustive { VerdictStatus::Proved } else { VerdictStatus::Bounded },
                    detail: Some(vs.iter().map(|v| v.verdict()).collect::<Vec<_>>().join("; ")),
                });
            }
        }
    }
    for (i, m) in spec.machines.iter_mut().enumerate() {
        if !machine_emittable(m) {
            m.verdict = Some(Verdict {
                status: VerdictStatus::Skipped,
                detail: Some("no initial state".into()),
            });
            continue;
        }
        if failed_m.contains(&i) {
            m.verdict = Some(Verdict {
                status: VerdictStatus::Failed,
                detail: None,
            });
        } else if let Some(c) = cert {
            if let Some(v) = c.machines.iter().find(|v| v.name == m.ident) {
                m.verdict = Some(Verdict {
                    status: if v.exhaustive { VerdictStatus::Proved } else { VerdictStatus::Bounded },
                    detail: Some(v.verdict()),
                });
            }
        }
    }
    FormalResult {
        generated,
        diags: out,
        compiled: !compiled.has_errors(),
        gate: compiled.gate,
    }
}

/// Whether the models of the document prove everything the requirement says.
///
/// A proof shows that a table is complete or that a machine has no dead end. It
/// says nothing about an unrelated sentence that happens to stand above the
/// table, so every normative sentence has to be a proved claim, point at the
/// attached model, or be the plain statement the model is nested under.
fn proved_by_models(spec: &Spec, r: &Requirement, sentences: &[Sentence]) -> bool {
    let ds: Vec<&Decision> = r.decisions.iter().map(|&i| &spec.decisions[i]).filter(|d| decision_emittable(d)).collect();
    let ms: Vec<&Machine> = r.machines.iter().map(|&i| &spec.machines[i]).filter(|m| machine_emittable(m)).collect();
    let modeled = !ds.is_empty() || !ms.is_empty();
    let nested = ds.iter().any(|d| d.nested) || ms.iter().any(|m| m.nested);
    let own: Vec<&Sentence> = sentences.iter().filter(|s| s.requirement.as_deref() == Some(&r.id)).collect();
    let claims = |s: &Sentence| -> Vec<&Claim> {
        spec.claims
            .iter()
            .filter(|c| c.requirement == s.requirement && c.line == s.line && c.text == s.text)
            .collect()
    };
    let relevant: Vec<&&Sentence> = own.iter().filter(|s| s.strength.is_some() || !claims(s).is_empty()).collect();
    if relevant.is_empty() {
        return modeled && (nested || refers_to_model(r));
    }
    relevant.iter().all(|s| {
        let cs = claims(s);
        if !cs.is_empty() {
            return cs.iter().all(|c| c.status == ClaimStatus::Proved);
        }
        modeled && (mentions_model(&s.text) || (nested && !s.strength.is_some_and(Strength::is_negative)))
    })
}

/// Verification level of each requirement, from what the gate will run and
/// what was decided against the models.
pub fn assign_verification(spec: &mut Spec, sentences: &[Sentence]) {
    let default_trace = !spec.meta.trace.is_empty();
    for ri in 0..spec.requirements.len() {
        let r = &spec.requirements[ri];
        let checks: Vec<&Embedded> = spec.embedded.iter().filter(|e| e.requirement.as_deref() == Some(&r.id)).collect();
        let level = if checks.iter().any(|e| e.formal) || !r.proofs.is_empty() || proved_by_models(spec, r, sentences) {
            Verification::Proved
        } else if !checks.is_empty() || !r.properties.is_empty() {
            Verification::Checked
        } else if !r.traces.is_empty() || default_trace {
            Verification::Traced
        } else {
            Verification::None
        };
        spec.requirements[ri].verification = level;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_render() {
        assert_eq!(pattern(&Pattern::Range { min: Some(0), max: Some(9) }), "0..=9");
        assert_eq!(pattern(&Pattern::Range { min: Some(10), max: None }), ">= 10");
        assert_eq!(
            pattern(&Pattern::Alt {
                of: vec![Pattern::Int { value: 1 }, Pattern::Int { value: 2 }]
            }),
            "1, 2"
        );
        assert_eq!(quote("a\"b\nc"), "\"a\\\"b\\nc\"");
    }
}
