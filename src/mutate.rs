//! `rubicon mutate`: break the spec a little and see whether anything notices.
//!
//! Coverage says that a check is attached to a requirement. A surviving mutant
//! says that the check would not have caught a mistake in it.
//!
//! Running the whole gate once per mutant would be too slow, and is not needed.
//! The `Bind:` commands run once, against the unmodified spec. When they pass,
//! the implementation is known to agree with the spec on every vector, so a
//! mutant is caught exactly when it disagrees with the spec on one of those
//! vectors. That comparison needs no process at all. Checks that do not depend
//! on the models (`Verify: run …`, `files …`) cannot change their outcome and
//! are not run.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use meta_lang::engine;
use meta_lang::ir::CheckKind;
use meta_lang::sema::Val;
use serde_json::{json, Value as JsonValue};

use crate::claims;
use crate::contract::{self, Domain, Value};
use crate::diag::{Lang, Severity};
use crate::formal;
use crate::ir::*;
use crate::vectors::pattern_sample_points;

/// Input tuples tried when looking for one that tells a mutant from the spec.
const MAX_PROBES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MutationKind {
    Boundary,
    Output,
    Transition,
}

impl MutationKind {
    fn name(self) -> &'static str {
        match self {
            MutationKind::Boundary => "boundary",
            MutationKind::Output => "output",
            MutationKind::Transition => "transition",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaughtBy {
    /// A vector of a `Bind:` command.
    Bind,
    /// A concrete `Examples:` row.
    Example,
    /// Another requirement that states a bound or a forbidden state.
    Claim(String),
    /// The spec itself stops compiling (a gap, a dead end, a broken law).
    Proof(&'static str),
}

impl CaughtBy {
    fn group(&self) -> &'static str {
        match self {
            CaughtBy::Bind => "bind",
            CaughtBy::Example => "example",
            CaughtBy::Claim(_) => "claim",
            CaughtBy::Proof(_) => "proof",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Mutant {
    pub kind: MutationKind,
    pub requirement: Option<String>,
    pub model: String,
    pub line: usize,
    /// 1-based row of the table (0 for a transition).
    pub row: usize,
    pub before: String,
    /// `None` when the element was deleted.
    pub after: Option<String>,
    /// An input on which the mutant and the spec give different answers.
    pub witness: Option<String>,
    /// The model is tested against the implementation.
    pub bound: bool,
    pub caught: Option<CaughtBy>,
}

pub struct MutateReport {
    pub path: String,
    pub mutants: Vec<Mutant>,
    /// Failures of the `Bind:` commands on the unmodified spec. Nothing can be
    /// concluded about the mutants until they pass.
    pub baseline_failures: Vec<String>,
}

impl MutateReport {
    pub fn survivors(&self) -> impl Iterator<Item = &Mutant> {
        self.mutants.iter().filter(|m| m.caught.is_none())
    }

    pub fn passed(&self) -> bool {
        self.baseline_failures.is_empty() && self.survivors().next().is_none()
    }
}

/// The edit itself, kept apart from its description.
enum Edit {
    Decision(usize, Box<Decision>),
    DropTransition(usize, usize),
}

struct Candidate {
    edit: Edit,
    mutant: Mutant,
}

/// Mutate every model of `spec`, or only those of the requirements in `only`.
/// `root` is the directory the gate runs in.
pub fn run(spec: &Spec, base_dir: &Path, root: &Path, only: &[String], lang: Lang) -> Result<MutateReport, String> {
    for id in only {
        if !spec.requirements.iter().any(|r| r.id == *id) {
            return Err(format!("no requirement `{id}` in `{}`", spec.source.path));
        }
    }
    let mut base = spec.clone();
    // Programs embedded in the document do not depend on the models.
    base.embedded.retain(|e| e.scope != EmbeddedScope::Program);
    let fr = formal::verify(&mut base, base_dir, lang);
    let mut gate = fr.gate.ok_or("the spec does not compile to a valid gate")?;
    let known: HashSet<(&str, String)> = fr.diags.iter().map(|d| (d.code, d.message.clone())).collect();
    let known_examples = contract::validate_scenarios(&base, lang).len();

    let wanted = |r: &Option<String>| only.is_empty() || r.as_ref().is_some_and(|r| only.contains(r));
    let mut candidates = Vec::new();
    for (i, d) in base.decisions.iter().enumerate().filter(|(_, d)| wanted(&d.requirement)) {
        decision_mutants(&base, i, d, &mut candidates);
    }
    for (i, m) in base.machines.iter().enumerate().filter(|(_, m)| wanted(&m.requirement)) {
        machine_mutants(i, m, &mut candidates);
    }

    // Keep only the conformance checks of the selected requirements: they are the
    // only ones that compare the implementation with a model.
    let ids: Vec<String> = only.iter().map(|id| crate::ident::sanitize_req_id(id)).collect();
    for r in &mut gate.requirements {
        let selected = ids.is_empty() || r.id.as_ref().is_some_and(|id| ids.contains(id));
        r.checks
            .retain(|c| selected && matches!(c.kind, CheckKind::DecisionConform(_) | CheckKind::MachineConform(_)));
    }
    gate.requirements.retain(|r| !r.checks.is_empty());
    let baseline_failures = run_baseline(&gate, root);
    if !baseline_failures.is_empty() {
        return Ok(MutateReport {
            path: spec.source.path.clone(),
            mutants: Vec::new(),
            baseline_failures,
        });
    }
    let plans = Plans::new(&gate);

    let mut mutants = Vec::new();
    for c in candidates {
        let mut m = c.mutant;
        m.bound = plans.has(&base, &c.edit);
        m.caught = if plans.catches(&base, &c.edit) {
            Some(CaughtBy::Bind)
        } else {
            let mut s = base.clone();
            match c.edit {
                Edit::Decision(i, ref d) => s.decisions[i] = (**d).clone(),
                Edit::DropTransition(i, t) => {
                    s.machines[i].transitions.remove(t);
                }
            }
            caught_by_spec(&mut s, &c.edit, &plans, base_dir, lang, &known, known_examples)
        };
        mutants.push(m);
    }
    mutants.sort_by_key(|m| m.line);
    Ok(MutateReport {
        path: spec.source.path.clone(),
        mutants,
        baseline_failures,
    })
}

fn run_baseline(gate: &meta_lang::ir::Gate, root: &Path) -> Vec<String> {
    if gate.requirements.is_empty() {
        return Vec::new();
    }
    let rep = engine::run(
        gate,
        &engine::Options {
            root: root.to_path_buf(),
            spec_rel: String::new(),
            base: None,
            only: Vec::new(),
            fail_fast: false,
            allow_ruler_changes: true,
            strict: false,
            only_new: false,
            skip_exec: false,
        },
    );
    let mut out = Vec::new();
    for r in &rep.requirements {
        for c in r.checks.iter().filter(|c| c.status == engine::Status::Fail) {
            let first = c.findings.first().map(|f| format!(": {}", f.message)).unwrap_or_default();
            out.push(format!("{} {}{first}", r.id.clone().unwrap_or_default(), c.summary));
        }
    }
    out
}

/// What notices the mutant when no `Bind:` vector does.
#[allow(clippy::too_many_arguments)]
fn caught_by_spec(
    s: &mut Spec,
    edit: &Edit,
    plans: &Plans,
    base_dir: &Path,
    lang: Lang,
    known: &HashSet<(&str, String)>,
    known_examples: usize,
) -> Option<CaughtBy> {
    if contract::validate_scenarios(s, lang).len() > known_examples {
        return Some(CaughtBy::Example);
    }
    let broken = s
        .claims
        .iter()
        .find(|c| c.status == ClaimStatus::Proved && claims::evaluate(s, &c.kind, lang).0 == ClaimStatus::Violated);
    if let Some(c) = broken {
        return Some(CaughtBy::Claim(c.requirement.clone().unwrap_or_else(|| format!("L{}", c.line))));
    }
    let fr = formal::verify(s, base_dir, lang);
    let new = fr
        .diags
        .iter()
        .find(|d| d.severity == Severity::Error && !known.contains(&(d.code, d.message.clone())));
    if let Some(d) = new {
        return Some(CaughtBy::Proof(d.code));
    }
    // Outputs computed by expressions: let meta-lang evaluate both tables.
    if let (Edit::Decision(i, _), Some(gate)) = (edit, &fr.gate) {
        if Plans::new(gate).disagrees(plans, &s.decisions[*i].ident) {
            return Some(CaughtBy::Bind);
        }
    }
    None
}

// ---- What the Bind commands exercise -----------------------------------

type Args = Vec<(String, Val)>;

#[derive(Default)]
struct Plans<'g> {
    /// decision ident → (row, inputs, expected output) of every vector
    decisions: BTreeMap<&'g str, Vec<(usize, &'g Args, &'g Val)>>,
    /// machine ident → (state, action) of every accepted step
    machines: BTreeMap<&'g str, HashSet<(String, String)>>,
}

impl<'g> Plans<'g> {
    fn new(gate: &'g meta_lang::ir::Gate) -> Self {
        let mut p = Plans::default();
        for c in gate.requirements.iter().flat_map(|r| &r.checks) {
            match &c.kind {
                CheckKind::DecisionConform(d) => {
                    let vs = d.vectors.iter().map(|v| (v.row_index, &v.args, &v.expected)).collect();
                    p.decisions.insert(&d.decision_name, vs);
                }
                CheckKind::MachineConform(m) => {
                    let mut steps = HashSet::new();
                    for t in &m.machine.traces {
                        // The first step of a trace starts in the initial state (empty here).
                        let mut state = String::new();
                        for s in &t.steps {
                            if s.expect_ok {
                                steps.insert((state.clone(), s.action.clone()));
                            }
                            if let Some(Val::Enum { variant, .. }) = s.expected_state.as_ref().and_then(|f| f.get("status")) {
                                state = variant.clone();
                            }
                        }
                    }
                    p.machines.insert(&m.machine.name, steps);
                }
                _ => {}
            }
        }
        p
    }

    fn has(&self, spec: &Spec, e: &Edit) -> bool {
        match e {
            Edit::Decision(i, _) => self.decisions.contains_key(spec.decisions[*i].ident.as_str()),
            Edit::DropTransition(i, _) => self.machines.contains_key(spec.machines[*i].ident.as_str()),
        }
    }

    /// The implementation agrees with the spec on every vector, so the mutant is
    /// caught when it answers one of them differently.
    fn catches(&self, spec: &Spec, e: &Edit) -> bool {
        match e {
            Edit::Decision(i, mutated) => {
                let d = &spec.decisions[*i];
                let Some(vs) = self.decisions.get(d.ident.as_str()) else { return false };
                vs.iter().any(|(row, args, _)| {
                    let Some(values) = args.iter().map(|(_, v)| to_value(v)).collect::<Option<Vec<_>>>() else {
                        return false;
                    };
                    differs(d, *row, mutated, &values)
                })
            }
            Edit::DropTransition(i, t) => {
                let m = &spec.machines[*i];
                let Some(steps) = self.machines.get(m.ident.as_str()) else { return false };
                let from = m.transitions[*t].from.clone();
                formal::machine_actions(m).into_iter().filter(|(_, ts)| ts.contains(t)).any(|(name, _)| {
                    steps.contains(&(from.clone(), name.clone())) || (m.initial.as_ref() == Some(&from) && steps.contains(&(String::new(), name)))
                })
            }
        }
    }

    fn disagrees(&self, other: &Plans, ident: &str) -> bool {
        let (Some(a), Some(b)) = (self.decisions.get(ident), other.decisions.get(ident)) else {
            return false;
        };
        a.iter().any(|(_, args, out)| b.iter().any(|(_, bargs, bout)| args == bargs && out != bout))
    }
}

fn to_value(v: &Val) -> Option<Value> {
    Some(match v {
        Val::Int(n) => Value::Int(*n),
        Val::Bool(b) => Value::Bool(*b),
        Val::Str(s) => Value::Str(s.clone()),
        Val::Enum { variant, .. } => Value::Enum {
            label: variant.clone(),
            ident: variant.clone(),
        },
        _ => return None,
    })
}

// ---- Decision tables ---------------------------------------------------

/// The row that decides these inputs.
fn matching_row(d: &Decision, inputs: &[Value]) -> Option<usize> {
    d.rows
        .iter()
        .position(|r| r.inputs.len() == inputs.len() && r.inputs.iter().zip(inputs).all(|(c, v)| v.matches_pattern(&c.pattern)))
}

/// Whether `mutated` certainly answers `inputs` differently from row `row` of
/// `d`. An expression is only compared with its own mutation.
fn differs(d: &Decision, row: usize, mutated: &Decision, inputs: &[Value]) -> bool {
    let Some(other) = matching_row(mutated, inputs) else {
        return true;
    };
    let (Some(a), Some(b)) = (d.rows.get(row), mutated.rows.get(other)) else {
        return false;
    };
    a.outputs.iter().zip(&b.outputs).any(|(x, y)| {
        let computed = matches!(x.pattern, Pattern::Expr { .. }) || matches!(y.pattern, Pattern::Expr { .. });
        x.pattern != y.pattern && (!computed || row == other)
    })
}

fn decision_mutants(spec: &Spec, index: usize, d: &Decision, out: &mut Vec<Candidate>) {
    if matches!(d.verdict.as_ref().map(|v| &v.status), Some(VerdictStatus::Skipped)) {
        return;
    }
    let mut push = |kind: MutationKind, row: usize, before: String, after: String, mutated: Decision| {
        // No input tells the two tables apart: the mutant is the same spec.
        let witness = match find_witness(spec, d, &mutated) {
            Witness::Found(w) => Some(w),
            Witness::Unknown => None,
            Witness::Equivalent => return,
        };
        out.push(Candidate {
            mutant: Mutant {
                kind,
                requirement: d.requirement.clone(),
                model: d.name.clone(),
                line: d.rows[row].line,
                row: row + 1,
                before,
                after: Some(after),
                witness,
                bound: false,
                caught: None,
            },
            edit: Edit::Decision(index, Box::new(mutated)),
        });
    };
    for (rows, col, mutated) in boundary_shifts(spec, d) {
        let row = rows[0];
        let show = |t: &Decision| format!("{} {}", d.inputs[col].label, formal::pattern(&t.rows[row].inputs[col].pattern));
        push(MutationKind::Boundary, row, show(d), show(&mutated), mutated.clone());
    }
    for (ri, r) in d.rows.iter().enumerate() {
        for (oi, cell) in r.outputs.iter().enumerate() {
            let domain = contract::resolve_domain(&d.outputs[oi].ty, &spec.types);
            let Some((pattern, raw)) = other_output(&cell.pattern, &domain) else {
                continue;
            };
            let mut m = d.clone();
            m.rows[ri].outputs[oi] = Cell { raw: raw.clone(), pattern };
            let before = shown(&cell.pattern);
            push(MutationKind::Output, ri, before, raw, m);
        }
    }
}

fn shown(p: &Pattern) -> String {
    match p {
        Pattern::Enum { label, .. } => label.clone(),
        p => formal::pattern(p),
    }
}

/// A different value of the same type: the next integer, the other boolean, the
/// next variant.
fn other_output(p: &Pattern, domain: &Domain) -> Option<(Pattern, String)> {
    let new = match p {
        Pattern::Int { value } => {
            let v = [value.checked_add(1), value.checked_sub(1)]
                .into_iter()
                .flatten()
                .find(|v| !matches!(domain, Domain::Int { .. }) || domain.contains(&Value::Int(*v)))?;
            Pattern::Int { value: v }
        }
        Pattern::Bool { value } => Pattern::Bool { value: !value },
        Pattern::Enum { ident, .. } => {
            let Domain::Enum(vs) = domain else { return None };
            let at = vs.iter().position(|v| v.ident == *ident)?;
            let next = &vs[(at + 1) % vs.len()];
            if next.ident == *ident {
                return None;
            }
            Pattern::Enum {
                label: next.label.clone(),
                ident: next.ident.clone(),
            }
        }
        Pattern::Expr { source } if matches!(domain, Domain::Int { .. }) => Pattern::Expr {
            source: format!("({source}) + 1"),
        },
        _ => return None,
    };
    let raw = shown(&new);
    Some((new, raw))
}

/// Inclusive bounds of an integer cell.
fn interval(p: &Pattern) -> Option<(Option<i64>, Option<i64>)> {
    match p {
        Pattern::Int { value } => Some((Some(*value), Some(*value))),
        Pattern::Range { min, max } => Some((*min, *max)),
        _ => None,
    }
}

fn range(min: Option<i64>, max: Option<i64>) -> Pattern {
    match (min, max) {
        (Some(a), Some(b)) if a == b => Pattern::Int { value: a },
        _ => Pattern::Range { min, max },
    }
}

fn overlaps(a: &Pattern, b: &Pattern) -> bool {
    match (a, b) {
        (Pattern::Any, _) | (_, Pattern::Any) => true,
        (Pattern::Alt { of }, o) | (o, Pattern::Alt { of }) => of.iter().any(|p| overlaps(p, o)),
        (Pattern::Enum { ident: x, .. }, Pattern::Enum { ident: y, .. }) => x == y,
        _ => match (interval(a), interval(b)) {
            (Some((al, ah)), Some((bl, bh))) => al.unwrap_or(i64::MIN) <= bh.unwrap_or(i64::MAX) && bl.unwrap_or(i64::MIN) <= ah.unwrap_or(i64::MAX),
            _ => a == b,
        },
    }
}

fn set_interval(d: &mut Decision, row: usize, col: usize, min: Option<i64>, max: Option<i64>) {
    let p = range(min, max);
    d.rows[row].inputs[col] = Cell {
        raw: formal::pattern(&p),
        pattern: p,
    };
}

/// Move each boundary by one: (rows that start at it, column, new table).
///
/// `0..=999 / >= 1000` becomes `0..=1000 / >= 1001`. Moving one side only would
/// leave a gap that the completeness proof rejects, which says nothing about
/// whether the implementation is tested at that boundary.
fn boundary_shifts(spec: &Spec, d: &Decision) -> Vec<(Vec<usize>, usize, Decision)> {
    let mut out = Vec::new();
    for col in 0..d.inputs.len() {
        let iv: Vec<Option<(Option<i64>, Option<i64>)>> = d.rows.iter().map(|r| r.inputs.get(col).and_then(|c| interval(&c.pattern))).collect();
        if d.policy == "first_match" {
            // Later rows take over whatever the row gives up.
            let (lo, hi) = match contract::resolve_domain(&d.inputs[col].ty, &spec.types) {
                Domain::Int { min, max } => (min, max),
                _ => (None, None),
            };
            for (ri, v) in iv.iter().enumerate() {
                let Some((min, max)) = *v else { continue };
                if min == max {
                    continue;
                }
                if let Some(a) = min.filter(|a| Some(*a) != lo).and_then(|a| a.checked_add(1)) {
                    let mut m = d.clone();
                    set_interval(&mut m, ri, col, Some(a), max);
                    out.push((vec![ri], col, m));
                }
                if let Some(b) = max.filter(|b| Some(*b) != hi).and_then(|b| b.checked_add(1)) {
                    let mut m = d.clone();
                    set_interval(&mut m, ri, col, min, Some(b));
                    out.push((vec![ri], col, m));
                }
            }
            continue;
        }
        let meet = |a: usize, b: usize| (0..d.inputs.len()).all(|k| k == col || overlaps(&d.rows[a].inputs[k].pattern, &d.rows[b].inputs[k].pattern));
        let mut done: HashSet<usize> = HashSet::new();
        for start in 0..d.rows.len() {
            let Some((Some(a), _)) = iv[start] else { continue };
            if done.contains(&start) {
                continue;
            }
            // Every row that touches this boundary for a common input moves with it.
            let (mut above, mut below) = (vec![start], Vec::new());
            loop {
                let before = above.len() + below.len();
                for (r, bounds) in iv.iter().enumerate() {
                    if bounds.is_some_and(|v| v.1.is_some() && v.1 == a.checked_sub(1)) && !below.contains(&r) && above.iter().any(|&u| meet(u, r)) {
                        below.push(r);
                    }
                    if bounds.is_some_and(|v| v.0 == Some(a)) && !above.contains(&r) && below.iter().any(|&l| meet(l, r)) {
                        above.push(r);
                    }
                }
                if above.len() + below.len() == before {
                    break;
                }
            }
            done.extend(&above);
            if below.is_empty() {
                continue;
            }
            above.sort_unstable();
            let fits_up = above.iter().all(|&r| iv[r].is_some_and(|v| v.1.is_none_or(|b| b > a)));
            let fits_down = below.iter().all(|&r| iv[r].is_some_and(|v| v.0.is_none_or(|b| b < a - 1)));
            let new = match (fits_up, fits_down) {
                (true, _) => a.checked_add(1),
                (false, true) => a.checked_sub(1),
                _ => None,
            };
            let Some(new) = new else { continue };
            let mut m = d.clone();
            for &r in &above {
                set_interval(&mut m, r, col, Some(new), iv[r].and_then(|v| v.1));
            }
            for &r in &below {
                set_interval(&mut m, r, col, iv[r].and_then(|v| v.0), Some(new - 1));
            }
            out.push((above, col, m));
        }
    }
    out
}

enum Witness {
    Found(String),
    Equivalent,
    /// Too many combinations to try, or outputs that only meta-lang can evaluate.
    Unknown,
}

/// An input on which the two tables answer differently.
fn find_witness(spec: &Spec, d: &Decision, mutated: &Decision) -> Witness {
    let mut columns: Vec<Vec<Value>> = Vec::new();
    for (ci, c) in d.inputs.iter().enumerate() {
        let domain = contract::resolve_domain(&c.ty, &spec.types);
        let mut vs: Vec<Value> = Vec::new();
        for r in d.rows.iter().chain(&mutated.rows) {
            for (v, _) in r.inputs.get(ci).map(|x| pattern_sample_points(&x.pattern, &domain)).unwrap_or_default() {
                if !vs.contains(&v) && (matches!(domain, Domain::Str) || domain.contains(&v)) {
                    vs.push(v);
                }
            }
        }
        if vs.iter().all(|v| matches!(v, Value::Int(_))) {
            vs.sort_by_key(|v| if let Value::Int(n) = v { *n } else { 0 });
        }
        columns.push(vs);
    }
    if columns.iter().any(Vec::is_empty) {
        return Witness::Unknown;
    }
    let total = columns.iter().try_fold(1usize, |a, c| a.checked_mul(c.len())).unwrap_or(usize::MAX);
    let mut unsure = total > MAX_PROBES;
    for n in 0..total.min(MAX_PROBES) {
        let mut k = n;
        let mut inputs = vec![Value::Int(0); columns.len()];
        for (ci, c) in columns.iter().enumerate().rev() {
            inputs[ci] = c[k % c.len()].clone();
            k /= c.len();
        }
        let Some(row) = matching_row(d, &inputs) else { continue };
        if differs(d, row, mutated, &inputs) {
            let args: Vec<String> = d
                .inputs
                .iter()
                .zip(&inputs)
                .map(|(c, v)| format!("{}: {}", c.label, v.display_label()))
                .collect();
            return Witness::Found(format!("({})", args.join(", ")));
        }
        unsure |= matching_row(mutated, &inputs) != Some(row) && d.rows.iter().any(|r| r.outputs.iter().any(|o| matches!(o.pattern, Pattern::Expr { .. })));
    }
    if unsure {
        Witness::Unknown
    } else {
        Witness::Equivalent
    }
}

// ---- State machines ----------------------------------------------------

fn machine_mutants(index: usize, m: &Machine, out: &mut Vec<Candidate>) {
    if m.initial.is_none() {
        return;
    }
    for (ti, t) in m.transitions.iter().enumerate() {
        let guard = t.guard.as_ref().map(|g| format!(" [{g}]")).unwrap_or_default();
        out.push(Candidate {
            edit: Edit::DropTransition(index, ti),
            mutant: Mutant {
                kind: MutationKind::Transition,
                requirement: m.requirement.clone(),
                model: m.name.clone(),
                line: t.line,
                row: 0,
                before: format!("{} --{}{guard}--> {}", claims::state_label(m, &t.from), t.event, claims::state_label(m, &t.to)),
                after: None,
                witness: None,
                bound: false,
                caught: None,
            },
        });
    }
}

// ---- Reports -----------------------------------------------------------

fn describe(m: &Mutant, lang: Lang) -> String {
    let who = m.requirement.clone().unwrap_or_else(|| format!("`{}`", m.model));
    match &m.after {
        Some(after) => format!("{who} {} {}  {} → {after}", lang.t("row", "行"), m.row, m.before),
        None => format!("{who}  {}  {}", m.before, lang.t("deleted", "を削除")),
    }
}

fn advice(m: &Mutant, lang: Lang) -> &'static str {
    match (m.bound, m.kind) {
        (false, MutationKind::Transition) => lang.t(
            "no `Bind:` tests this state machine against the implementation",
            "この状態遷移を実装と照合する `照合:` がありません",
        ),
        (false, _) => lang.t(
            "no `Bind:` tests this table against the implementation",
            "この判定表を実装と照合する `照合:` がありません",
        ),
        (true, _) => lang.t(
            "the `Bind:` vectors never reach this case; add a concrete `Examples:` row",
            "`照合:` のベクタがこのケースを通りません。`Examples:` に具体例を追加してください",
        ),
    }
}

fn groups(r: &MutateReport) -> [(&'static str, usize); 4] {
    ["bind", "example", "claim", "proof"].map(|g| (g, r.mutants.iter().filter(|m| m.caught.as_ref().is_some_and(|c| c.group() == g)).count()))
}

fn summary(r: &MutateReport, lang: Lang) -> String {
    let survived = r.survivors().count();
    let names = [
        ("bind", "Bind", "照合"),
        ("example", "examples", "具体例"),
        ("claim", "other requirements", "他の要件"),
        ("proof", "proof", "証明"),
    ];
    let by: Vec<String> = groups(r)
        .iter()
        .zip(names)
        .filter(|((_, n), _)| *n > 0)
        .map(|((_, n), (_, en, ja))| format!("{} {n}", lang.t(en, ja)))
        .collect();
    let by = if by.is_empty() { String::new() } else { format!(" ({})", by.join(" · ")) };
    let (total, caught) = (r.mutants.len(), r.mutants.len() - survived);
    match lang {
        Lang::En => format!("{total} mutants · {caught} caught{by} · {survived} survived"),
        Lang::Ja => format!("変異 {total}件 · 検出 {caught}件{by} · 生存 {survived}件"),
    }
}

/// Human and agent output. The agent form has no color and names the next step
/// for each survivor.
pub fn render_text(r: &MutateReport, color: bool, lang: Lang) -> String {
    let paint = |code: &str, s: &str| if color { format!("\x1b[{code}m{s}\x1b[0m") } else { s.to_string() };
    let mut o = String::new();
    if !r.baseline_failures.is_empty() {
        o.push_str(&format!(
            "{}: {}\n",
            paint("1;31", "error"),
            lang.t(
                "the implementation does not match the spec yet; fix this before mutating",
                "実装が仕様と一致していません。先にこの不一致を直してください",
            )
        ));
        for f in &r.baseline_failures {
            o.push_str(&format!("  {f}\n"));
        }
        return o;
    }
    if r.mutants.is_empty() {
        o.push_str(lang.t(
            "nothing to mutate: no decision table or state machine\n",
            "変異させる対象がありません（判定表も状態遷移もありません）\n",
        ));
        return o;
    }
    for m in r.survivors() {
        o.push_str(&format!(
            "{}: {}   {}\n  --> {}:{}\n",
            paint("1;33", lang.t("survived", "生存")),
            describe(m, lang),
            lang.t("no check fails", "どのチェックも失敗しない"),
            r.path,
            m.line
        ));
        if let Some(w) = &m.witness {
            o.push_str(&format!("  = {}: {w}\n", lang.t("untested input", "検査されていない入力")));
        }
        o.push_str(&format!("  = help: {}\n", advice(m, lang)));
    }
    if r.survivors().next().is_some() {
        o.push('\n');
    }
    let mark = if r.passed() { paint("1;32", "✓") } else { paint("1;31", "✗") };
    o.push_str(&format!("{mark} {}\n", summary(r, lang)));
    o
}

pub fn render_json(r: &MutateReport) -> JsonValue {
    let survived = r.survivors().count();
    json!({
        "schema": "rubicon.mutate/v1",
        "spec": r.path,
        "passed": r.passed(),
        "baseline_failures": r.baseline_failures,
        "summary": {
            "mutants": r.mutants.len(),
            "caught": r.mutants.len() - survived,
            "survived": survived,
            "caught_by": groups(r).into_iter().map(|(k, n)| (k.to_string(), json!(n))).collect::<serde_json::Map<_, _>>(),
        },
        "mutants": r.mutants.iter().map(|m| {
            let mut o = json!({
                "kind": m.kind.name(),
                "model": m.model,
                "line": m.line,
                "before": m.before,
                "bound": m.bound,
                "survived": m.caught.is_none(),
            });
            let map = o.as_object_mut().expect("an object literal");
            if let Some(x) = &m.requirement {
                map.insert("requirement".into(), json!(x));
            }
            if m.row > 0 {
                map.insert("row".into(), json!(m.row));
            }
            if let Some(x) = &m.after {
                map.insert("after".into(), json!(x));
            }
            if let Some(x) = &m.witness {
                map.insert("witness".into(), json!(x));
            }
            if let Some(c) = &m.caught {
                map.insert("caught_by".into(), json!(c.group()));
                match c {
                    CaughtBy::Claim(id) => { map.insert("claim".into(), json!(id)); }
                    CaughtBy::Proof(code) => { map.insert("rule".into(), json!(code)); }
                    _ => {}
                }
            }
            o
        }).collect::<Vec<_>>(),
    })
}
