//! Requirement sentences decided against the models of the same document.
//!
//! Two fixed sentence forms are recognized, in English and Japanese:
//!
//! - `A Cancelled order MUST NOT become Shipped` / `取消の注文は出荷済みになってはならない`:
//!   no path of the state machine leads from one state to the other.
//! - `fee MUST be at most 40` / `手数料は最大40とする`: no row of a decision table
//!   outputs a value outside the bound.
//!
//! The whole sentence has to fit the form. A condition, an exception or any
//! other extra word makes it an ordinary sentence, which is left unverified
//! rather than decided on a guess.

use regex::Regex;
use std::collections::{HashSet, VecDeque};
use std::sync::OnceLock;

use crate::contract::norm;
use crate::diag::{Diagnostic, Lang};
use crate::extract::cells::strip_thousands;
use crate::extract::{constraint, Sentence};
use crate::ir::*;
use crate::lexicon::Strength;
use crate::text::{looks_japanese, nfkc, squash};

/// Find and decide every claim in the document.
pub fn decide(spec: &Spec, sentences: &[Sentence], lang: Lang) -> Vec<Claim> {
    let mut out = Vec::new();
    for (i, s) in sentences.iter().enumerate() {
        if s.strength == Some(Strength::May) {
            continue;
        }
        // `… MUST NOT become Shipped. However, an admin may …`
        let excepted = sentences
            .get(i + 1)
            .is_some_and(|n| n.requirement == s.requirement && (n.requirement.is_some() || n.line == s.line) && is_exception(&n.text));
        if excepted {
            continue;
        }
        let mut kinds: Vec<ClaimKind> = never_becomes(spec, s).into_iter().collect();
        if kinds.is_empty() {
            kinds = output_bounds(spec, s);
        }
        for kind in kinds {
            let (status, detail) = evaluate(spec, &kind, lang);
            out.push(Claim {
                requirement: s.requirement.clone(),
                text: s.text.clone(),
                line: s.line,
                strength: s.strength,
                kind,
                status,
                detail,
            });
        }
    }
    out
}

fn is_exception(s: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)^\s*(?:ただし|但し|例外|なお、例外|however\b|except\b|unless\b|exceptions?\b|but\b)").unwrap())
        .is_match(s)
}

// ---- Recognition -------------------------------------------------------

/// A sentence prepared for matching: NFKC, without quotes or a final period.
fn clean(s: &str) -> String {
    let t: String = nfkc(s)
        .chars()
        .filter(|c| !matches!(c, '`' | '"' | '“' | '”' | '「' | '」' | '『' | '』' | '*'))
        .collect();
    squash(&t).trim_end_matches(['。', '.', ' ']).to_string()
}

/// Regex alternatives for the states of a machine, longest first so that
/// `Paid Out` wins over `Paid`.
fn state_alternatives(m: &Machine, japanese: bool) -> String {
    let mut names: Vec<String> = m
        .states
        .iter()
        .flat_map(|v| [clean(&v.label), v.ident.clone()])
        .map(|n| if japanese { n.replace(' ', "") } else { n })
        .filter(|n| !n.is_empty())
        .collect();
    names.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()).then(a.cmp(b)));
    names.dedup();
    names.iter().map(|n| regex::escape(n)).collect::<Vec<_>>().join("|")
}

fn find_state<'m>(m: &'m Machine, name: &str) -> Option<&'m Variant> {
    let n = norm(name);
    m.states.iter().find(|v| norm(&v.label) == n || norm(&v.ident) == n)
}

const EN_NOT: &str = r"(?:must not|shall not|should not|mustn't|shouldn't|shan't)(?: ever)?";

fn english_forms(st: &str) -> [String; 3] {
    let verb = r"(?:(?P<d1>directly) )?(?:become|enter|reach|(?:transition|move|go|change|switch|return|progress|proceed)(?: back)?(?: directly)? (?:in)?to|turn into)";
    let to = format!(r"(?:the )?(?P<to>{st})(?: (?:state|status))?(?: again)?(?: (?P<d2>directly))?$");
    let article = r"(?:(?:an?|the|any|every|each) )?";
    [
        // A Cancelled order MUST NOT become Shipped
        format!(r"(?i)^{article}(?P<from>{st})(?: (?P<noun>[a-z][a-z -]*?))? {EN_NOT} {verb} {to}"),
        // An order that is Cancelled MUST NOT become Shipped / Once Cancelled, an order MUST NOT …
        format!(
            r"(?i)^(?:{article}(?P<noun>[a-z][a-z -]*?) (?:(?:that|which) (?:is|has been|was|became) )?(?:in (?:the )?)?|(?:once|after becoming) )(?P<from>{st})(?: (?:state|status))?(?:, {article}(?P<noun2>[a-z][a-z -]*?))? {EN_NOT} {verb} {to}"
        ),
        // An order MUST NOT move from Cancelled to Shipped
        format!(
            r"(?i)^{article}(?P<noun>[a-z][a-z -]*?) {EN_NOT} (?:(?P<d1>directly) )?(?:transition|move|go|change|switch|return|progress|proceed)(?: back)?(?: (?P<d3>directly))? from (?:the )?(?P<from>{st})(?: (?:state|status))? (?:directly )?to {to}"
        ),
    ]
}

fn japanese_forms(st: &str) -> [String; 2] {
    let noun = r"[^、。はがをのにへとから]{1,12}";
    let end = concat!(
        r"(?P<d1>直接)?(?:",
        r"(?:なって|(?:遷移|移行|変更|復帰)(?:し|させ)て|変わって|変えて|戻って|戻して|進んで|進めて|移って|移して|して)は(?:ならない|いけない)",
        r"|(?:ならない|(?:遷移|移行|変更|復帰)(?:し|させ)ない|変わらない|戻らない|戻さない|進まない|移らない|しない)(?:こと|ものとする|ようにすること)",
        r")$"
    );
    let suffix = r"(?:状態|ステータス)?";
    [
        // 取消の注文は出荷済みになってはならない / 注文は取消から出荷済みに遷移してはならない
        format!(
            r"(?i)^(?:(?P<pre>{noun})は、?)?(?:一度|いったん)?(?P<from>{st}){suffix}(?:(?:の|になった|となった|にある|である|した|された)(?P<noun>{noun}))?(?:は|が|を|から)、?(?P<d2>直接)?(?P<to>{st}){suffix}(?:に|へ|と)(?:は)?{end}"
        ),
        // 取消になった後は、出荷済みにしてはならない
        format!(
            r"(?i)^(?:(?P<pre>{noun})は、?)?(?:一度|いったん)?(?P<from>{st}){suffix}(?:になった|となった|にした)(?:後|あと|ら)(?:は)?、?(?:(?P<noun>{noun})(?:は|を)、?)?(?P<to>{st}){suffix}(?:に|へ|と)(?:は)?{end}"
        ),
    ]
}

/// Words between the state and the verb may only name the thing that has the
/// state (`order`, or the words of the machine's name). `VIP order` narrows the
/// claim to something the machine does not model.
fn plain_noun(noun: &str, m: &Machine) -> bool {
    let words = noun.split_whitespace().count();
    let n = norm(noun);
    const NOT_NOUNS: &[&str] = &[
        "if", "when", "unless", "without", "with", "by", "before", "until", "after", "not", "non", "no", "only", "never",
    ];
    if noun.split_whitespace().any(|w| NOT_NOUNS.contains(&w.to_lowercase().as_str())) {
        return false;
    }
    words <= 1 || norm(&m.name).contains(&n)
}

fn never_becomes(spec: &Spec, s: &Sentence) -> Option<ClaimKind> {
    if !s.strength.is_some_and(Strength::is_negative) {
        return None;
    }
    let japanese = looks_japanese(&s.text);
    let mut text = clean(&s.text);
    if japanese {
        text.retain(|c| c != ' ');
    }
    let mut found: Vec<(usize, ClaimKind)> = Vec::new();
    for (mi, m) in spec.machines.iter().enumerate() {
        if m.states.len() < 2 {
            continue;
        }
        let st = state_alternatives(m, japanese);
        let forms: Vec<String> = if japanese {
            japanese_forms(&st).to_vec()
        } else {
            english_forms(&st).to_vec()
        };
        for f in forms {
            // A pathological label could overflow the regex size limit: no claim then.
            let Ok(re) = Regex::new(&f) else { continue };
            let Some(c) = re.captures(&text) else { continue };
            let nouns_ok = ["noun", "noun2", "pre"].iter().all(|g| c.name(g).is_none_or(|n| plain_noun(n.as_str(), m)));
            let (Some(from), Some(to)) = (find_state(m, &c["from"]), find_state(m, &c["to"])) else {
                continue;
            };
            if !nouns_ok || from.ident == to.ident {
                continue;
            }
            let direct = text.contains("直接") || text.to_lowercase().split(' ').any(|w| w == "directly");
            found.push((
                mi,
                ClaimKind::NeverBecomes {
                    machine: mi,
                    from: from.ident.clone(),
                    to: to.ident.clone(),
                    direct,
                },
            ));
            break;
        }
    }
    if found.len() > 1 {
        // Several machines have both states: only the requirement's own one is meant.
        found.retain(|(mi, _)| s.requirement.is_some() && spec.machines[*mi].requirement == s.requirement);
    }
    (found.len() == 1).then(|| found.remove(0).1)
}

fn output_bounds(spec: &Spec, s: &Sentence) -> Vec<ClaimKind> {
    static R: OnceLock<[Regex; 3]> = OnceLock::new();
    let [en, ja_end, article] = R.get_or_init(|| {
        [
            Regex::new(r"(?i)\s(?:must|shall|should)(?:\s+not)?\s+(?:be\s+)?(?:at least|at most|no more than|no less than|no fewer than|fewer than|less than|more than|greater than|exceed|exactly|within|up to|under|over|below|above|between)\s").unwrap(),
            Regex::new(r"^(?:で|に|と|て|を)?(?:なければならない|なくてはならない|なければいけない|なくてはいけない|する|すること|しなければならない|あること|あるものとする|するものとする|はならない|はいけない|収めること|収める)?$").unwrap(),
            Regex::new(r"(?i)^(?:the|an?|every|each|any)?\s*$").unwrap(),
        ]
    });
    // Without a modal, a bound counts only inside a requirement (`fee は最大 40`).
    if s.strength.is_none() && s.requirement.is_none() {
        return Vec::new();
    }
    let negative = s.strength.is_some_and(Strength::is_negative);
    let japanese = looks_japanese(&s.text);
    let mut text = strip_thousands(&clean(&s.text));
    if japanese {
        text.retain(|c| c != ' ');
    }
    let cs = constraint::extract(&text, negative, s.line, s.requirement.as_deref());
    let [c] = cs.as_slice() else { return Vec::new() };
    let Some(at) = text.find(&c.text) else { return Vec::new() };
    let (before, after) = (&text[..at], &text[at + c.text.len()..]);
    let whole = if japanese {
        // `で`+`なければならない`: the particle and the ending are matched apart.
        before.is_empty() && ja_end.is_match(after)
    } else {
        article.is_match(before) && after.trim().is_empty() && en.is_match(&c.text)
    };
    if !whole {
        return Vec::new();
    }
    let subject = norm(&c.subject);
    let mut out = Vec::new();
    for (di, d) in spec.decisions.iter().enumerate() {
        for (oi, o) in d.outputs.iter().enumerate() {
            let named =
                norm(&o.label) == subject || norm(&o.ident) == subject || (d.outputs.len() == 1 && (norm(&d.name) == subject || norm(&d.ident) == subject));
            let is_int = d
                .rows
                .iter()
                .any(|r| r.outputs.get(oi).is_some_and(|x| matches!(x.pattern, Pattern::Int { .. })));
            if named && is_int && !units_differ(o.unit.as_deref(), c.unit.as_deref()) {
                out.push(ClaimKind::OutputBound {
                    decision: di,
                    output: oi,
                    lower: c.lower.clone(),
                    upper: c.upper.clone(),
                    unit: c.unit.clone(),
                });
            }
        }
    }
    out
}

fn family(u: &str) -> (String, f64) {
    constraint::unit_family(u)
}

/// Both sides name a unit and the units measure different things.
fn units_differ(a: Option<&str>, b: Option<&str>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if family(a).0 != family(b).0)
}

// ---- Decision ----------------------------------------------------------

/// Decide a claim against the current models.
pub fn evaluate(spec: &Spec, kind: &ClaimKind, lang: Lang) -> (ClaimStatus, Option<String>) {
    match kind {
        ClaimKind::NeverBecomes { machine, from, to, direct } => {
            let m = &spec.machines[*machine];
            if let Some(p) = path(m, from, to, *direct, false) {
                return (ClaimStatus::Violated, Some(render_path(m, &p)));
            }
            if let Some(p) = path(m, from, to, *direct, true) {
                return (
                    ClaimStatus::Undecided,
                    Some(format!(
                        "{}: {}",
                        lang.t("possible only if every condition holds", "すべての条件が成り立つ場合だけ到達します"),
                        render_path(m, &p)
                    )),
                );
            }
            (ClaimStatus::Proved, None)
        }
        ClaimKind::OutputBound { decision, output, unit, .. } => {
            let d = &spec.decisions[*decision];
            if let Some(ri) = offending_row(spec, kind) {
                return (ClaimStatus::Violated, Some(render_row(d, ri, *output)));
            }
            if ambiguous_unit(d.outputs[*output].unit.as_deref(), unit.as_deref()) {
                return (
                    ClaimStatus::Undecided,
                    Some(
                        lang.t(
                            "only one of the sentence and the column states a unit",
                            "本文と列の片方にしか単位が書かれていません",
                        )
                        .to_string(),
                    ),
                );
            }
            let computed = d
                .rows
                .iter()
                .find(|r| !matches!(r.outputs.get(*output).map(|c| &c.pattern), Some(Pattern::Int { .. })));
            if let Some(r) = computed {
                return (
                    ClaimStatus::Undecided,
                    Some(format!(
                        "{} (L{})",
                        lang.t("a row computes its output with an expression", "出力を式で計算する行があります"),
                        r.line
                    )),
                );
            }
            (ClaimStatus::Proved, None)
        }
    }
}

/// `500` against `1 s`: the scale of the bare number is unknown. A bare number
/// next to `円` or `回` has only one reading.
fn ambiguous_unit(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(u), None) | (None, Some(u)) => matches!(family(u).0.as_str(), "ms" | "B"),
        _ => false,
    }
}

/// The first row whose output is outside the bound.
fn offending_row(spec: &Spec, kind: &ClaimKind) -> Option<usize> {
    let ClaimKind::OutputBound {
        decision,
        output,
        lower,
        upper,
        unit,
    } = kind
    else {
        return None;
    };
    let d = &spec.decisions[*decision];
    let col = d.outputs[*output].unit.as_deref();
    if ambiguous_unit(col, unit.as_deref()) {
        return None;
    }
    let col_factor = col.map(|u| family(u).1).unwrap_or(1.0);
    let factor = unit.as_deref().map(|u| family(u).1).unwrap_or(1.0);
    d.rows.iter().position(|r| {
        let Some(Pattern::Int { value }) = r.outputs.get(*output).map(|c| &c.pattern) else {
            return false;
        };
        let v = *value as f64 * col_factor;
        let below = lower.as_ref().is_some_and(|b| {
            let n = b.value * factor;
            v < n || (v == n && !b.inclusive)
        });
        let above = upper.as_ref().is_some_and(|b| {
            let n = b.value * factor;
            v > n || (v == n && !b.inclusive)
        });
        below || above
    })
}

/// Shortest path from `from` to `to` (indices into `transitions`). Guarded
/// transitions are followed only when `guarded`.
fn path(m: &Machine, from: &str, to: &str, direct: bool, guarded: bool) -> Option<Vec<usize>> {
    let usable = |t: &Transition| guarded || t.guard.is_none();
    if direct {
        return m.transitions.iter().position(|t| t.from == from && t.to == to && usable(t)).map(|i| vec![i]);
    }
    let mut seen: HashSet<&str> = HashSet::from([from]);
    let mut queue: VecDeque<(&str, Vec<usize>)> = VecDeque::from([(from, Vec::new())]);
    while let Some((s, p)) = queue.pop_front() {
        for (i, t) in m.transitions.iter().enumerate().filter(|(_, t)| t.from == s && usable(t)) {
            let mut next = p.clone();
            next.push(i);
            if t.to == to {
                return Some(next);
            }
            if seen.insert(&t.to) {
                queue.push_back((&t.to, next));
            }
        }
    }
    None
}

pub fn state_label<'m>(m: &'m Machine, ident: &'m str) -> &'m str {
    m.states.iter().find(|v| v.ident == ident).map(|v| v.label.as_str()).unwrap_or(ident)
}

/// `Cancelled --reopen--> Waiting --pay--> Paid`
fn render_path(m: &Machine, p: &[usize]) -> String {
    let mut out = p.first().map(|&i| state_label(m, &m.transitions[i].from).to_string()).unwrap_or_default();
    for &i in p {
        let t = &m.transitions[i];
        let guard = t.guard.as_ref().map(|g| format!(" [{g}]")).unwrap_or_default();
        out.push_str(&format!(" --{}{guard}--> {}", t.event, state_label(m, &t.to)));
    }
    out
}

/// `(plan: Pro, months: 0) → fee 50`
fn render_row(d: &Decision, ri: usize, output: usize) -> String {
    let r = &d.rows[ri];
    let ins: Vec<String> = d.inputs.iter().zip(&r.inputs).map(|(c, v)| format!("{}: {}", c.label, v.raw)).collect();
    format!("({}) → {} {}", ins.join(", "), d.outputs[output].label, r.outputs[output].raw)
}

// ---- Diagnostics -------------------------------------------------------

/// `RB0508` and `RB0605` for violated claims, and the same codes as notes for
/// claims that were recognized but could not be decided.
pub fn diagnostics(spec: &Spec, lang: Lang) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for c in &spec.claims {
        let who = c.requirement.clone().map(|r| format!("{r} ")).unwrap_or_default();
        let who_ja = c.requirement.clone().map(|r| format!("{r} が")).unwrap_or_else(|| "本文が".to_string());
        let who_en = if who.is_empty() { "this sentence ".to_string() } else { who };
        let (code, model, model_line) = match &c.kind {
            ClaimKind::NeverBecomes { machine, .. } => ("RB0605", &spec.machines[*machine].name, spec.machines[*machine].line),
            ClaimKind::OutputBound { decision, .. } => ("RB0508", &spec.decisions[*decision].name, spec.decisions[*decision].line),
        };
        let what = match (&c.kind, lang) {
            (ClaimKind::NeverBecomes { .. }, Lang::En) => "the state machine",
            (ClaimKind::NeverBecomes { .. }, Lang::Ja) => "状態遷移",
            (ClaimKind::OutputBound { .. }, Lang::En) => "the decision table",
            (ClaimKind::OutputBound { .. }, Lang::Ja) => "判定表",
        };
        let detail = c.detail.clone().unwrap_or_default();
        let mut d = match c.status {
            ClaimStatus::Proved => continue,
            ClaimStatus::Violated => {
                let msg = match lang {
                    Lang::En => format!("{who_en}contradicts {what} `{model}`"),
                    Lang::Ja => format!("{who_ja}{what} `{model}` と矛盾しています"),
                };
                // `SHOULD NOT` leaves room for a justified exception.
                if matches!(c.strength, Some(Strength::Should | Strength::ShouldNot)) {
                    Diagnostic::warning(code, c.line, msg)
                } else {
                    Diagnostic::error(code, c.line, msg)
                }
            }
            ClaimStatus::Undecided => {
                let msg = match lang {
                    Lang::En => format!("{who_en}could not be decided against {what} `{model}`"),
                    Lang::Ja => format!("{who_ja}{what} `{model}` と矛盾しないかを判定できません"),
                };
                Diagnostic::note(code, c.line, msg)
            }
        };
        if !detail.is_empty() {
            d = d.note_line(detail);
        }
        if c.status == ClaimStatus::Violated {
            d = match &c.kind {
                ClaimKind::NeverBecomes { machine, from, to, direct } => {
                    let m = &spec.machines[*machine];
                    if let Some(last) = path(m, from, to, *direct, false).and_then(|p| p.last().copied()) {
                        d = d.related(m.transitions[last].line, lang.t("the path ends here", "この遷移で到達します"));
                    }
                    if *direct {
                        d.help(lang.t(
                            "remove the transition, or correct the requirement",
                            "この遷移を削除するか、要件を直してください",
                        ))
                    } else {
                        d.help(lang.t(
                            "remove a transition on the path, or write `directly` if only the single step is forbidden",
                            "経路上の遷移を削除してください。1回の遷移だけを禁じる場合は「直接」と書いてください",
                        ))
                    }
                }
                ClaimKind::OutputBound { .. } => {
                    if let (Some(ri), ClaimKind::OutputBound { decision, .. }) = (offending_row(spec, &c.kind), &c.kind) {
                        d = d.related(
                            spec.decisions[*decision].rows[ri].line,
                            lang.t("this row outputs a value outside the bound", "この行の出力が範囲外です"),
                        );
                    }
                    d.help(lang.t("correct the row or the bound", "行の値か、要件の範囲を直してください"))
                }
            };
        } else {
            d = d.related(model_line, lang.t("compared with this model", "比較したモデル"));
        }
        out.push(d.req(c.requirement.as_deref()));
    }
    out
}

/// `RB0608`: events that arrive in a state the machine says nothing about.
pub fn undefined_events(spec: &Spec, lang: Lang) -> Vec<Diagnostic> {
    const SHOWN: usize = 8;
    let mut out = Vec::new();
    for m in &spec.machines {
        // Without an event column the transitions have no events to be exhaustive about.
        if m.otherwise.is_some() || m.transitions.iter().any(|t| t.event.starts_with("→ ")) {
            continue;
        }
        let mut events: Vec<(&str, &str)> = Vec::new();
        for t in &m.transitions {
            if !events.iter().any(|(id, _)| *id == t.event_ident) {
                events.push((&t.event_ident, &t.event));
            }
        }
        let mut pairs = Vec::new();
        for s in m.states.iter().filter(|s| !m.terminal.contains(&s.ident)) {
            for (id, label) in &events {
                if !m.transitions.iter().any(|t| t.from == s.ident && t.event_ident == *id) {
                    pairs.push(format!("{} × {label}", s.label));
                }
            }
        }
        if pairs.is_empty() {
            continue;
        }
        let n = pairs.len();
        let mut list = pairs.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
        if n > SHOWN {
            list.push_str(&match lang {
                Lang::En => format!(", and {} more", n - SHOWN),
                Lang::Ja => format!("、ほか{}件", n - SHOWN),
            });
        }
        let msg = match lang {
            Lang::En => format!(
                "{n} state and event {} no defined behavior ({})",
                if n == 1 { "combination has" } else { "combinations have" },
                m.name
            ),
            Lang::Ja => format!("動作が定義されていない状態とイベントの組が{n}件あります ({})", m.name),
        };
        out.push(
            Diagnostic::note("RB0608", m.line, msg)
                .req(m.requirement.as_deref())
                .note_line(list)
                .help(lang.t(
                    "add the missing transitions, or close the blanks with `Otherwise: reject` (or `ignore`) next to the table",
                    "足りない遷移を追加するか、意図した空欄なら表の近くに `それ以外: 拒否`（または `無視`）と書いてください",
                )),
        );
    }
    out
}
