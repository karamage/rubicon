//! Generative test vector synthesis (Positive, Boundary Value Analysis, Negative).
//!
//! Inspired by `specmatic`'s generative boundary & negative contract testing,
//! implemented deterministically over `rubicon`'s typed IR:
//! - Decision tables → exact BVA partition vectors + out-of-domain negative vectors
//! - State machines  → shortest-path 100% transition coverage + invalid-transition negative vectors
//! - Constraints     → numeric boundary tuples (`lo-1`, `lo`, `hi`, `hi+1`)

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde::Serialize;
use serde_json::{json, Value as JsonValue};

use crate::contract::{self, DecisionEval, Domain, Value};
use crate::extract::constraint;
use crate::ir::*;

pub const VECTORS_SCHEMA: &str = "rubicon.vectors/v1";
const MAX_VECTORS_PER_ROW: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorKind {
    Positive,
    Boundary,
    Negative,
}

#[derive(Clone, Debug, Serialize)]
pub struct DecisionVector {
    pub kind: VectorKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row_line: Option<usize>,
    pub inputs: BTreeMap<String, JsonValue>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub expected: BTreeMap<String, JsonValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expect: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Human-readable input labels (kept parallel for Gherkin synthesis).
    #[serde(skip)]
    pub input_labels: Vec<String>,
    #[serde(skip)]
    pub output_labels: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DecisionVectors {
    pub name: String,
    pub ident: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    pub line: usize,
    pub vectors: Vec<DecisionVector>,
}

#[derive(Clone, Debug, Serialize)]
pub struct MachineStep {
    pub from: String,
    pub event: String,
    pub to: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct MachineVector {
    pub kind: VectorKind,
    pub start: String,
    pub steps: Vec<MachineStep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invalid_event: Option<String>,
    pub expect: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip)]
    pub target_state: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct MachineVectors {
    pub name: String,
    pub ident: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    pub line: usize,
    pub vectors: Vec<MachineVector>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ConstraintPoint {
    pub kind: VectorKind,
    pub value: f64,
    pub expect: &'static str,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ConstraintVectors {
    pub subject: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    pub line: usize,
    pub points: Vec<ConstraintPoint>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct VectorSummary {
    pub total: usize,
    pub positive: usize,
    pub boundary: usize,
    pub negative: usize,
    pub decisions: usize,
    pub machines: usize,
    pub constraints: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct VectorSuite {
    pub schema: &'static str,
    pub spec: String,
    pub source: String,
    pub summary: VectorSummary,
    pub decisions: Vec<DecisionVectors>,
    pub machines: Vec<MachineVectors>,
    pub constraints: Vec<ConstraintVectors>,
}

fn bva_int_range(lo: Option<i64>, hi: Option<i64>) -> Vec<(Value, bool)> {
    let mut pts: Vec<(i64, bool)> = Vec::new();
    match (lo, hi) {
        (Some(a), Some(b)) if a <= b => {
            pts.push((a, true));
            if let Some(a1) = a.checked_add(1) {
                if a1 < b {
                    pts.push((a1, false));
                }
            }
            if let Some(b1) = b.checked_sub(1) {
                if b1 > a.saturating_add(1) {
                    pts.push((b1, false));
                }
            }
            if b > a {
                pts.push((b, true));
            }
        }
        (Some(a), None) => {
            pts.push((a, true));
            if let Some(a1) = a.checked_add(1) {
                pts.push((a1, false));
            }
        }
        (None, Some(b)) => {
            if let Some(b1) = b.checked_sub(1) {
                pts.push((b1, false));
            }
            pts.push((b, true));
        }
        (None, None) => {
            pts.push((0, false));
        }
        _ => {}
    }
    let mut seen = HashSet::new();
    pts.into_iter().filter(|(n, _)| seen.insert(*n)).map(|(n, b)| (Value::Int(n), b)).collect()
}

/// Concrete representative and boundary values that satisfy `pat` inside `domain`.
pub fn pattern_sample_points(pat: &Pattern, domain: &Domain) -> Vec<(Value, bool)> {
    match pat {
        Pattern::Int { value } => vec![(Value::Int(*value), true)],
        Pattern::Bool { value } => vec![(Value::Bool(*value), false)],
        Pattern::Enum { label, ident } => vec![(
            Value::Enum {
                label: label.clone(),
                ident: ident.clone(),
            },
            false,
        )],
        Pattern::Str { value } => vec![(Value::Str(value.clone()), false)],
        Pattern::Range { min, max } => {
            let (dlo, dhi) = match domain {
                Domain::Int { min: a, max: b } => (*a, *b),
                _ => (None, None),
            };
            let eff_lo = match (*min, dlo) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            let eff_hi = match (*max, dhi) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            bva_int_range(eff_lo, eff_hi)
        }
        Pattern::Any => match domain {
            Domain::Enum(vs) => vs
                .iter()
                .map(|v| {
                    (
                        Value::Enum {
                            label: v.label.clone(),
                            ident: v.ident.clone(),
                        },
                        false,
                    )
                })
                .collect(),
            Domain::Bool => vec![(Value::Bool(true), false), (Value::Bool(false), false)],
            Domain::Int { min, max } => bva_int_range(*min, *max),
            Domain::Str => vec![(Value::Str("any".to_string()), false)],
        },
        Pattern::Alt { of } => {
            let mut out = Vec::new();
            let mut seen = HashSet::new();
            for sub in of {
                for (v, b) in pattern_sample_points(sub, domain) {
                    if seen.insert(v.clone()) {
                        out.push((v, b));
                    }
                }
            }
            out
        }
        Pattern::Expr { .. } => Vec::new(),
    }
}

fn cartesian_capped(choices: &[Vec<(Value, bool)>], cap: usize) -> Vec<(Vec<Value>, bool)> {
    if choices.iter().any(Vec::is_empty) {
        return Vec::new();
    }
    let total: usize = choices.iter().try_fold(1usize, |acc, c| acc.checked_mul(c.len())).unwrap_or(usize::MAX);
    if total <= cap {
        let mut acc: Vec<(Vec<Value>, bool)> = vec![(Vec::new(), false)];
        for col in choices {
            let mut next = Vec::with_capacity(acc.len() * col.len());
            for (prefix, is_b) in &acc {
                for (v, vb) in col {
                    let mut row = prefix.clone();
                    row.push(v.clone());
                    next.push((row, *is_b || *vb));
                }
            }
            acc = next;
        }
        return acc;
    }
    // When full Cartesian exceeds `cap`, emit one-factor-at-a-time around the first
    // representative value so every column boundary is still covered deterministically.
    let base: Vec<Value> = choices.iter().map(|c| c[0].0.clone()).collect();
    let mut out = vec![(base.clone(), choices.iter().any(|c| c[0].1))];
    let mut seen: HashSet<Vec<Value>> = HashSet::from([base.clone()]);
    for (ci, col) in choices.iter().enumerate() {
        for (v, vb) in col {
            let mut tuple = base.clone();
            tuple[ci] = v.clone();
            if seen.insert(tuple.clone()) {
                out.push((tuple, *vb));
                if out.len() >= cap {
                    return out;
                }
            }
        }
    }
    out
}

/// Generate positive, boundary, and (optionally) negative test vectors for a single decision table.
pub fn decision_vectors(d: &Decision, types: &[TypeDef], include_negative: bool) -> DecisionVectors {
    let domains: Vec<Domain> = d.inputs.iter().map(|c| contract::resolve_domain(&c.ty, types)).collect();
    let mut vectors = Vec::new();
    let mut seen_inputs: HashSet<Vec<Value>> = HashSet::new();
    let mut baseline_positive: Option<Vec<Value>> = None;

    for row in &d.rows {
        if row.inputs.len() != d.inputs.len() {
            continue;
        }
        let choices: Vec<Vec<(Value, bool)>> = row
            .inputs
            .iter()
            .zip(domains.iter())
            .map(|(cell, dom)| pattern_sample_points(&cell.pattern, dom))
            .collect();
        for (vals, is_boundary) in cartesian_capped(&choices, MAX_VECTORS_PER_ROW) {
            if !seen_inputs.insert(vals.clone()) {
                continue;
            }
            if let DecisionEval::Matched { line, outputs, .. } = contract::eval_decision(d, &vals) {
                if baseline_positive.is_none() {
                    baseline_positive = Some(vals.clone());
                }
                let mut inputs_map = BTreeMap::new();
                let mut in_labels = Vec::new();
                for (col, val) in d.inputs.iter().zip(vals.iter()) {
                    inputs_map.insert(col.ident.clone(), val.to_json());
                    in_labels.push(val.display_label());
                }
                let mut expected_map = BTreeMap::new();
                let mut out_labels = Vec::new();
                for (col, val) in d.outputs.iter().zip(outputs.iter()) {
                    expected_map.insert(col.ident.clone(), val.to_json());
                    out_labels.push(val.display_label());
                }
                vectors.push(DecisionVector {
                    kind: if is_boundary { VectorKind::Boundary } else { VectorKind::Positive },
                    row_line: Some(line),
                    inputs: inputs_map,
                    expected: expected_map,
                    expect: Some("accept"),
                    reason: None,
                    input_labels: in_labels,
                    output_labels: out_labels,
                });
            }
        }
    }

    if include_negative {
        if let Some(base) = baseline_positive {
            for (ci, (col, dom)) in d.inputs.iter().zip(domains.iter()).enumerate() {
                let neg_cases: Vec<(JsonValue, String, String)> = match dom {
                    Domain::Int { min, max } => {
                        let mut v = Vec::new();
                        if let Some(lo) = *min {
                            if let Some(below) = lo.checked_sub(1) {
                                v.push((json!(below), below.to_string(), format!("`{}` below minimum ({lo})", col.label)));
                            }
                        }
                        if let Some(hi) = *max {
                            if let Some(above) = hi.checked_add(1) {
                                v.push((json!(above), above.to_string(), format!("`{}` above maximum ({hi})", col.label)));
                            }
                        }
                        v
                    }
                    Domain::Enum(_) => {
                        let declared = types
                            .iter()
                            .any(|t| t.origin == Origin::Declared && (t.ident == col.ty || contract::norm(&t.name) == contract::norm(&col.label)));
                        if declared {
                            vec![(
                                json!("__INVALID__"),
                                "__INVALID__".to_string(),
                                format!("`{}` outside declared enum variants", col.label),
                            )]
                        } else {
                            Vec::new()
                        }
                    }
                    Domain::Bool | Domain::Str => Vec::new(),
                };
                for (bad_json, bad_label, reason) in neg_cases {
                    let mut inputs_map = BTreeMap::new();
                    let mut in_labels = Vec::new();
                    for (k, (c, v)) in d.inputs.iter().zip(base.iter()).enumerate() {
                        if k == ci {
                            inputs_map.insert(c.ident.clone(), bad_json.clone());
                            in_labels.push(bad_label.clone());
                        } else {
                            inputs_map.insert(c.ident.clone(), v.to_json());
                            in_labels.push(v.display_label());
                        }
                    }
                    vectors.push(DecisionVector {
                        kind: VectorKind::Negative,
                        row_line: None,
                        inputs: inputs_map,
                        expected: BTreeMap::new(),
                        expect: Some("reject"),
                        reason: Some(reason),
                        input_labels: in_labels,
                        output_labels: vec!["REJECT".to_string(); d.outputs.len()],
                    });
                }
            }
        }
    }

    DecisionVectors {
        name: d.name.clone(),
        ident: d.ident.clone(),
        requirement: d.requirement.clone(),
        line: d.line,
        vectors,
    }
}

/// Generate positive shortest-path transition coverage vectors and negative
/// disallowed-transition vectors for a state machine.
pub fn machine_vectors(m: &Machine, include_negative: bool) -> MachineVectors {
    let mut vectors = Vec::new();
    let Some(init) = &m.initial else {
        return MachineVectors {
            name: m.name.clone(),
            ident: m.ident.clone(),
            requirement: m.requirement.clone(),
            line: m.line,
            vectors,
        };
    };

    let state_label = |ident: &str| -> String {
        m.states
            .iter()
            .find(|v| v.ident == ident)
            .map(|v| v.label.clone())
            .unwrap_or_else(|| ident.to_string())
    };

    // BFS shortest paths from `init` to every reachable state.
    let mut paths: HashMap<&str, Vec<MachineStep>> = HashMap::new();
    paths.insert(init.as_str(), Vec::new());
    let mut q = VecDeque::from([init.as_str()]);
    while let Some(s) = q.pop_front() {
        let cur_path = paths[s].clone();
        for t in m.transitions.iter().filter(|t| t.from == s) {
            if !paths.contains_key(t.to.as_str()) {
                let mut next_path = cur_path.clone();
                next_path.push(MachineStep {
                    from: state_label(&t.from),
                    event: t.event.clone(),
                    to: state_label(&t.to),
                });
                paths.insert(t.to.as_str(), next_path);
                q.push_back(t.to.as_str());
            }
        }
    }

    // Positive: cover every reachable transition.
    for t in &m.transitions {
        let Some(prefix) = paths.get(t.from.as_str()) else {
            continue;
        };
        let mut steps = prefix.clone();
        steps.push(MachineStep {
            from: state_label(&t.from),
            event: t.event.clone(),
            to: state_label(&t.to),
        });
        let is_term = m.terminal.contains(&t.to);
        vectors.push(MachineVector {
            kind: if is_term { VectorKind::Boundary } else { VectorKind::Positive },
            start: state_label(init),
            steps,
            invalid_event: None,
            expect: if is_term { "terminal" } else { "accept" },
            reason: None,
            target_state: state_label(&t.to),
        });
    }

    // Negative: for each reachable state and declared event with no outgoing transition,
    // verify the transition is rejected (or ignored, when the spec says so).
    let ignored = m.otherwise.as_deref() == Some("ignore");
    if include_negative {
        let mut events: Vec<(&str, &str)> = Vec::new();
        for t in &m.transitions {
            if !events.iter().any(|(id, _)| *id == t.event_ident.as_str()) {
                events.push((t.event_ident.as_str(), t.event.as_str()));
            }
        }
        for s in &m.states {
            let Some(prefix) = paths.get(s.ident.as_str()) else {
                continue;
            };
            for (ev_id, ev_label) in &events {
                let allowed = m.transitions.iter().any(|t| t.from == s.ident && t.event_ident == *ev_id);
                if !allowed {
                    let is_term = m.terminal.contains(&s.ident);
                    vectors.push(MachineVector {
                        kind: VectorKind::Negative,
                        start: state_label(init),
                        steps: prefix.clone(),
                        invalid_event: Some((*ev_label).to_string()),
                        expect: if ignored { "ignore" } else { "reject" },
                        reason: Some(if ignored {
                            format!("`{ev_label}` must be ignored in `{}`", s.label)
                        } else if is_term {
                            format!("`{}` is a terminal state; `{ev_label}` must be rejected", s.label)
                        } else {
                            format!("`{ev_label}` is not allowed from `{}`", s.label)
                        }),
                        target_state: s.label.clone(),
                    });
                }
            }
        }
    }

    MachineVectors {
        name: m.name.clone(),
        ident: m.ident.clone(),
        requirement: m.requirement.clone(),
        line: m.line,
        vectors,
    }
}

/// Generate boundary & negative test values for every satisfiable numeric constraint group.
pub fn constraint_vectors(spec: &Spec, include_negative: bool) -> Vec<ConstraintVectors> {
    let mut groups: BTreeMap<&str, Vec<&Constraint>> = BTreeMap::new();
    for c in &spec.constraints {
        groups.entry(c.key.as_str()).or_default().push(c);
    }
    let mut out = Vec::new();
    for (_, cs) in groups {
        if cs.iter().enumerate().any(|(i, a)| cs.iter().skip(i + 1).any(|b| constraint::conflicts(a, b))) {
            continue;
        }
        let mut lo: Option<(f64, bool)> = None;
        let mut hi: Option<(f64, bool)> = None;
        for c in &cs {
            if let Some(b) = &c.lower {
                lo = Some(match lo {
                    None => (b.value, b.inclusive),
                    Some((v, inc)) if b.value > v || (b.value == v && !b.inclusive && inc) => (b.value, b.inclusive),
                    Some(prev) => prev,
                });
            }
            if let Some(b) = &c.upper {
                hi = Some(match hi {
                    None => (b.value, b.inclusive),
                    Some((v, inc)) if b.value < v || (b.value == v && !b.inclusive && inc) => (b.value, b.inclusive),
                    Some(prev) => prev,
                });
            }
        }
        let mut points = Vec::new();
        if let Some((v, inc)) = lo {
            let valid_edge = if inc { v } else { v + 1.0 };
            let invalid_edge = if inc { v - 1.0 } else { v };
            if include_negative {
                points.push(ConstraintPoint {
                    kind: VectorKind::Negative,
                    value: invalid_edge,
                    expect: "reject",
                    reason: format!("below lower bound ({})", if inc { format!(">= {v}") } else { format!("> {v}") }),
                });
            }
            points.push(ConstraintPoint {
                kind: VectorKind::Boundary,
                value: valid_edge,
                expect: "accept",
                reason: "at lower bound".to_string(),
            });
        }
        if let Some((v, inc)) = hi {
            let valid_edge = if inc { v } else { v - 1.0 };
            let invalid_edge = if inc { v + 1.0 } else { v };
            if !points.iter().any(|p| (p.value - valid_edge).abs() < 1e-9 && p.expect == "accept") {
                points.push(ConstraintPoint {
                    kind: VectorKind::Boundary,
                    value: valid_edge,
                    expect: "accept",
                    reason: "at upper bound".to_string(),
                });
            }
            if include_negative {
                points.push(ConstraintPoint {
                    kind: VectorKind::Negative,
                    value: invalid_edge,
                    expect: "reject",
                    reason: format!("above upper bound ({})", if inc { format!("<= {v}") } else { format!("< {v}") }),
                });
            }
        }
        if !points.is_empty() {
            out.push(ConstraintVectors {
                subject: cs[0].subject.clone(),
                unit: cs[0].unit.clone(),
                line: cs[0].line,
                points,
            });
        }
    }
    out
}

/// Synthesize the complete deterministic test vector suite for `spec`.
pub fn synthesize(spec: &Spec, include_negative: bool) -> VectorSuite {
    let decisions: Vec<DecisionVectors> = spec.decisions.iter().map(|d| decision_vectors(d, &spec.types, include_negative)).collect();
    let machines: Vec<MachineVectors> = spec.machines.iter().map(|m| machine_vectors(m, include_negative)).collect();
    let constraints = constraint_vectors(spec, include_negative);

    let mut summary = VectorSummary {
        decisions: decisions.len(),
        machines: machines.len(),
        constraints: constraints.len(),
        ..Default::default()
    };
    let mut count = |k: VectorKind| {
        summary.total += 1;
        match k {
            VectorKind::Positive => summary.positive += 1,
            VectorKind::Boundary => summary.boundary += 1,
            VectorKind::Negative => summary.negative += 1,
        }
    };
    for d in &decisions {
        for v in &d.vectors {
            count(v.kind);
        }
    }
    for m in &machines {
        for v in &m.vectors {
            count(v.kind);
        }
    }
    for c in &constraints {
        for p in &c.points {
            count(p.kind);
        }
    }

    VectorSuite {
        schema: VECTORS_SCHEMA,
        spec: spec.meta.name.clone(),
        source: spec.source.path.clone(),
        summary,
        decisions,
        machines,
        constraints,
    }
}
