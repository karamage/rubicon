//! Specmatic-style backward compatibility and breaking-change analysis between
//! two versions of a specification (`rubicon compat old.md new.md` or
//! `rubicon compat spec.md --base main`).
//!
//! Uses contravariant-input / covariant-output contract rules and exhaustive
//! behavioral evaluation of decision tables and state machines.

use std::collections::{BTreeMap, HashSet};

use serde::Serialize;
use serde_json::{json, Value as JsonValue};

use crate::contract::{self, DecisionEval, Domain, Value};
use crate::diag::Lang;
use crate::extract::constraint;
use crate::ir::*;
use crate::lexicon::Strength;
use crate::vectors;

pub const COMPAT_SCHEMA: &str = "rubicon.compat/v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Impact {
    Breaking,
    Warning,
    Compatible,
}

impl Impact {
    pub fn label(self) -> &'static str {
        match self {
            Impact::Breaking => "breaking",
            Impact::Warning => "warning",
            Impact::Compatible => "compatible",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CompatChange {
    pub code: &'static str,
    pub impact: Impact,
    pub subject: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CompatReport {
    pub schema: &'static str,
    pub old_path: String,
    pub new_path: String,
    pub compatible: bool,
    pub breaking: usize,
    pub warnings: usize,
    pub additive: usize,
    pub changes: Vec<CompatChange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompatFormat {
    Human,
    Agent,
    Json,
    Github,
    Markdown,
}

impl CompatFormat {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "human" | "text" => Self::Human,
            "agent" | "llm" => Self::Agent,
            "json" => Self::Json,
            "github" | "gha" => Self::Github,
            "markdown" | "md" => Self::Markdown,
            _ => return None,
        })
    }
}

/// Compare `old` and `new` specs and classify every change as Breaking, Warning,
/// or Compatible.
pub fn compare(old: &Spec, new: &Spec, lang: Lang) -> CompatReport {
    let mut changes = Vec::new();
    compare_types(old, new, lang, &mut changes);
    compare_decisions(old, new, lang, &mut changes);
    compare_machines(old, new, lang, &mut changes);
    compare_constraints(old, new, lang, &mut changes);
    compare_requirements(old, new, lang, &mut changes);

    changes.sort_by(|a, b| {
        (a.impact, a.code, a.new_line.unwrap_or(0), a.old_line.unwrap_or(0), &a.subject).cmp(&(
            b.impact,
            b.code,
            b.new_line.unwrap_or(0),
            b.old_line.unwrap_or(0),
            &b.subject,
        ))
    });

    let breaking = changes.iter().filter(|c| c.impact == Impact::Breaking).count();
    let warnings = changes.iter().filter(|c| c.impact == Impact::Warning).count();
    let additive = changes.iter().filter(|c| c.impact == Impact::Compatible).count();

    CompatReport {
        schema: COMPAT_SCHEMA,
        old_path: old.source.path.clone(),
        new_path: new.source.path.clone(),
        compatible: breaking == 0,
        breaking,
        warnings,
        additive,
        changes,
    }
}

fn type_roles(spec: &Spec, td: &TypeDef) -> (bool, bool) {
    let mut used_in = false;
    let mut used_out = false;
    for d in &spec.decisions {
        if d.inputs
            .iter()
            .any(|c| c.ty == td.ident || contract::norm(&c.label) == contract::norm(&td.name))
        {
            used_in = true;
        }
        if d.outputs
            .iter()
            .any(|c| c.ty == td.ident || contract::norm(&c.label) == contract::norm(&td.name))
        {
            used_out = true;
        }
    }
    if !used_in && !used_out {
        // Default: treat unreferenced declared types as input contracts.
        used_in = true;
    }
    (used_in, used_out)
}

fn compare_types(old: &Spec, new: &Spec, lang: Lang, out: &mut Vec<CompatChange>) {
    for ot in old.types.iter().filter(|t| t.origin == Origin::Declared) {
        let nt = new
            .types
            .iter()
            .find(|t| t.ident == ot.ident || contract::norm(&t.name) == contract::norm(&ot.name));
        let Some(nt) = nt else {
            out.push(CompatChange {
                code: "BC0101",
                impact: Impact::Breaking,
                subject: ot.name.clone(),
                message: format!("{} `{}`", lang.t("declared type removed:", "宣言された型が削除されました:"), ot.name),
                old_line: Some(ot.line),
                new_line: None,
                detail: None,
                help: Some(
                    lang.t(
                        "keep the type or deprecate it in a new major version",
                        "型を維持するか、メジャーバージョン更新として扱ってください",
                    )
                    .into(),
                ),
            });
            continue;
        };
        let (used_in, used_out) = type_roles(old, ot);
        match (&ot.kind, &nt.kind) {
            (TypeKind::Enum { variants: ov }, TypeKind::Enum { variants: nv }) => {
                for v in ov {
                    let exists = nv.iter().any(|x| x.ident == v.ident || contract::norm(&x.label) == contract::norm(&v.label));
                    if !exists {
                        out.push(CompatChange {
                            code: "BC0103",
                            impact: Impact::Breaking,
                            subject: ot.name.clone(),
                            message: format!(
                                "{} `{}` (`{}`)",
                                lang.t("enum variant removed from", "列挙型の値が削除されました:"),
                                ot.name,
                                v.label
                            ),
                            old_line: Some(ot.line),
                            new_line: Some(nt.line),
                            detail: None,
                            help: Some(
                                lang.t(
                                    "removing an enum value breaks existing callers and consumers",
                                    "列挙値の削除は既存の呼び出し側・利用側を破壊します",
                                )
                                .into(),
                            ),
                        });
                    }
                }
                for v in nv {
                    let existed = ov.iter().any(|x| x.ident == v.ident || contract::norm(&x.label) == contract::norm(&v.label));
                    if !existed {
                        if used_out {
                            out.push(CompatChange {
                                code: "BC0104",
                                impact: Impact::Breaking,
                                subject: ot.name.clone(),
                                message: format!(
                                    "{} `{}` (`{}`)",
                                    lang.t("new enum variant added to output type", "出力型の列挙に新しい値が追加されました:"),
                                    ot.name,
                                    v.label
                                ),
                                old_line: Some(ot.line),
                                new_line: Some(nt.line),
                                detail: Some(
                                    lang.t(
                                        "outputs are covariant: existing consumers may not handle the new variant",
                                        "出力は共変です。既存の利用側が新しい値を処理できない可能性があります",
                                    )
                                    .into(),
                                ),
                                help: None,
                            });
                        } else {
                            out.push(CompatChange {
                                code: "BC0106",
                                impact: Impact::Compatible,
                                subject: ot.name.clone(),
                                message: format!(
                                    "{} `{}` (`{}`)",
                                    lang.t("new enum variant added to input type", "入力型の列挙に新しい値が追加されました:"),
                                    ot.name,
                                    v.label
                                ),
                                old_line: Some(ot.line),
                                new_line: Some(nt.line),
                                detail: None,
                                help: None,
                            });
                        }
                    }
                }
            }
            (TypeKind::Int { min: omin, max: omax }, TypeKind::Int { min: nmin, max: nmax }) => {
                let narrowed_lo = match (omin, nmin) {
                    (None, Some(_)) => true,
                    (Some(a), Some(b)) if b > a => true,
                    _ => false,
                };
                let narrowed_hi = match (omax, nmax) {
                    (None, Some(_)) => true,
                    (Some(a), Some(b)) if b < a => true,
                    _ => false,
                };
                let widened_lo = match (omin, nmin) {
                    (Some(_), None) => true,
                    (Some(a), Some(b)) if b < a => true,
                    _ => false,
                };
                let widened_hi = match (omax, nmax) {
                    (Some(_), None) => true,
                    (Some(a), Some(b)) if b > a => true,
                    _ => false,
                };
                if used_in && (narrowed_lo || narrowed_hi) {
                    out.push(CompatChange {
                        code: "BC0105",
                        impact: Impact::Breaking,
                        subject: ot.name.clone(),
                        message: format!(
                            "{} `{}` ({} → {})",
                            lang.t("input integer domain narrowed:", "入力の整数範囲が狭められました:"),
                            ot.name,
                            Domain::Int { min: *omin, max: *omax }.describe(),
                            Domain::Int { min: *nmin, max: *nmax }.describe(),
                        ),
                        old_line: Some(ot.line),
                        new_line: Some(nt.line),
                        detail: Some(
                            lang.t("previously valid inputs are now rejected", "以前有効だった入力が拒否されるようになります")
                                .into(),
                        ),
                        help: None,
                    });
                } else if used_out && (widened_lo || widened_hi) {
                    out.push(CompatChange {
                        code: "BC0105",
                        impact: Impact::Breaking,
                        subject: ot.name.clone(),
                        message: format!(
                            "{} `{}` ({} → {})",
                            lang.t("output integer domain widened:", "出力の整数範囲が広げられました:"),
                            ot.name,
                            Domain::Int { min: *omin, max: *omax }.describe(),
                            Domain::Int { min: *nmin, max: *nmax }.describe(),
                        ),
                        old_line: Some(ot.line),
                        new_line: Some(nt.line),
                        detail: Some(
                            lang.t(
                                "existing consumers may receive out-of-range outputs",
                                "既存の利用側が想定範囲外の出力を受け取る可能性があります",
                            )
                            .into(),
                        ),
                        help: None,
                    });
                } else if widened_lo || widened_hi {
                    out.push(CompatChange {
                        code: "BC0106",
                        impact: Impact::Compatible,
                        subject: ot.name.clone(),
                        message: format!(
                            "{} `{}` ({} → {})",
                            lang.t("input integer domain widened:", "入力の整数範囲が広げられました:"),
                            ot.name,
                            Domain::Int { min: *omin, max: *omax }.describe(),
                            Domain::Int { min: *nmin, max: *nmax }.describe(),
                        ),
                        old_line: Some(ot.line),
                        new_line: Some(nt.line),
                        detail: None,
                        help: None,
                    });
                }
            }
            (TypeKind::Bool, TypeKind::Bool) => {}
            _ => {
                out.push(CompatChange {
                    code: "BC0102",
                    impact: Impact::Breaking,
                    subject: ot.name.clone(),
                    message: format!("{} `{}`", lang.t("type kind changed:", "型の種類が変更されました:"), ot.name),
                    old_line: Some(ot.line),
                    new_line: Some(nt.line),
                    detail: None,
                    help: None,
                });
            }
        }
    }
}

fn find_matching_decision<'a>(new: &'a Spec, old_d: &Decision) -> Option<&'a Decision> {
    new.decisions
        .iter()
        .find(|d| d.ident == old_d.ident)
        .or_else(|| new.decisions.iter().find(|d| contract::norm(&d.name) == contract::norm(&old_d.name)))
        .or_else(|| {
            old_d
                .requirement
                .as_deref()
                .and_then(|r| new.decisions.iter().find(|d| d.requirement.as_deref() == Some(r)))
        })
}

fn collect_probe_tuples(d_old: &Decision, old_types: &[TypeDef], d_new: &Decision, new_types: &[TypeDef]) -> Vec<Vec<Value>> {
    let old_doms: Vec<Domain> = d_old.inputs.iter().map(|c| contract::resolve_domain(&c.ty, old_types)).collect();
    let new_doms: Vec<Domain> = d_new.inputs.iter().map(|c| contract::resolve_domain(&c.ty, new_types)).collect();

    // Collect boundary values per column from BOTH old and new tables, filtered to old_dom!
    let mut per_col: Vec<Vec<Value>> = vec![Vec::new(); d_old.inputs.len()];
    for (ci, (odom, ndom)) in old_doms.iter().zip(new_doms.iter()).enumerate() {
        let mut seen = HashSet::new();
        let mut push_if_in_old = |v: Value| {
            if odom.contains(&v) && seen.insert(v.clone()) {
                per_col[ci].push(v);
            }
        };
        for row in &d_old.rows {
            if let Some(cell) = row.inputs.get(ci) {
                for (v, _) in vectors::pattern_sample_points(&cell.pattern, odom) {
                    push_if_in_old(v);
                }
            }
        }
        for row in &d_new.rows {
            if let Some(cell) = row.inputs.get(ci) {
                for (v, _) in vectors::pattern_sample_points(&cell.pattern, ndom) {
                    push_if_in_old(v);
                }
            }
        }
        // Sort integer probes ascending so counterexamples report the minimal boundary witness.
        if per_col[ci].iter().all(|v| matches!(v, Value::Int(_))) {
            per_col[ci].sort_by_key(|v| match v {
                Value::Int(n) => *n,
                _ => 0,
            });
        }
    }

    if per_col.iter().any(Vec::is_empty) {
        return Vec::new();
    }
    let total: usize = per_col.iter().try_fold(1usize, |a, v| a.checked_mul(v.len())).unwrap_or(usize::MAX);
    if total <= 512 {
        let mut acc: Vec<Vec<Value>> = vec![Vec::new()];
        for col in &per_col {
            let mut next = Vec::with_capacity(acc.len() * col.len());
            for prefix in &acc {
                for v in col {
                    let mut r = prefix.clone();
                    r.push(v.clone());
                    next.push(r);
                }
            }
            acc = next;
        }
        return acc;
    }
    // Cap deterministically for very wide tables by sampling each old row's points.
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for row in &d_old.rows {
        let choices: Vec<Vec<(Value, bool)>> = row
            .inputs
            .iter()
            .zip(old_doms.iter())
            .map(|(c, dom)| vectors::pattern_sample_points(&c.pattern, dom))
            .collect();
        if choices.iter().any(Vec::is_empty) {
            continue;
        }
        let base: Vec<Value> = choices.iter().map(|c| c[0].0.clone()).collect();
        if seen.insert(base.clone()) {
            out.push(base.clone());
        }
        for (ci, col) in choices.iter().enumerate() {
            for (v, _) in col {
                let mut t = base.clone();
                t[ci] = v.clone();
                if seen.insert(t.clone()) {
                    out.push(t);
                    if out.len() >= 512 {
                        return out;
                    }
                }
            }
        }
    }
    out
}

fn compare_decisions(old: &Spec, new: &Spec, lang: Lang, out: &mut Vec<CompatChange>) {
    let mut matched_new = HashSet::new();
    for od in &old.decisions {
        let Some(nd) = find_matching_decision(new, od) else {
            out.push(CompatChange {
                code: "BC0201",
                impact: Impact::Breaking,
                subject: od.name.clone(),
                message: format!("{} `{}`", lang.t("decision table removed:", "判定表が削除されました:"), od.name),
                old_line: Some(od.line),
                new_line: None,
                detail: None,
                help: None,
            });
            continue;
        };
        matched_new.insert(nd.ident.clone());
        if od.inputs.len() != nd.inputs.len() || od.outputs.len() != nd.outputs.len() {
            out.push(CompatChange {
                code: "BC0202",
                impact: Impact::Breaking,
                subject: od.name.clone(),
                message: format!(
                    "{} `{}` ({}→{} inputs, {}→{} outputs)",
                    lang.t("decision table signature changed:", "判定表の列構成が変更されました:"),
                    od.name,
                    od.inputs.len(),
                    nd.inputs.len(),
                    od.outputs.len(),
                    nd.outputs.len()
                ),
                old_line: Some(od.line),
                new_line: Some(nd.line),
                detail: None,
                help: None,
            });
            continue;
        }

        // Specmatic-style behavioral contract verification: run every old-domain
        // partition & boundary input through both old and new decision tables!
        // Deduplicate by (old_line, new_line, old_out, new_out) so each broken
        // partition reports a single crisp counterexample instead of noisy repeats.
        let probes = collect_probe_tuples(od, &old.types, nd, &new.types);
        let mut seen_diffs: HashSet<(usize, Option<usize>, Vec<Value>, Option<Vec<Value>>)> = HashSet::new();
        for tuple in probes {
            let DecisionEval::Matched {
                line: oline, outputs: oouts, ..
            } = contract::eval_decision(od, &tuple)
            else {
                continue;
            };
            let input_str = od
                .inputs
                .iter()
                .zip(tuple.iter())
                .map(|(c, v)| format!("{}={}", c.label, v.display_label()))
                .collect::<Vec<_>>()
                .join(", ");
            match contract::eval_decision(nd, &tuple) {
                DecisionEval::Matched {
                    line: nline, outputs: nouts, ..
                } => {
                    if oouts != nouts && seen_diffs.insert((oline, Some(nline), oouts.clone(), Some(nouts.clone()))) {
                        let ov = oouts.iter().map(Value::display_label).collect::<Vec<_>>().join(", ");
                        let nv = nouts.iter().map(Value::display_label).collect::<Vec<_>>().join(", ");
                        out.push(CompatChange {
                            code: "BC0203",
                            impact: Impact::Breaking,
                            subject: od.name.clone(),
                            message: format!(
                                "{} `{}` ({input_str}): `{ov}` → `{nv}`",
                                lang.t("decision table behavior changed:", "判定表の挙動が変わりました:"),
                                od.name
                            ),
                            old_line: Some(oline),
                            new_line: Some(nline),
                            detail: Some(
                                lang.t(
                                    "existing callers passing this input now receive a different output",
                                    "この入力に対する出力が変わり、既存クライアントとの後方互換性が壊れます",
                                )
                                .into(),
                            ),
                            help: None,
                        });
                    }
                }
                DecisionEval::Uncovered => {
                    if seen_diffs.insert((oline, None, oouts.clone(), None)) {
                        out.push(CompatChange {
                            code: "BC0203",
                            impact: Impact::Breaking,
                            subject: od.name.clone(),
                            message: format!(
                                "{} `{}` ({input_str})",
                                lang.t(
                                    "previously handled input is no longer covered in",
                                    "以前処理されていた入力が判定表で未カバーになりました:"
                                ),
                                od.name
                            ),
                            old_line: Some(oline),
                            new_line: Some(nd.line),
                            detail: None,
                            help: None,
                        });
                    }
                }
                DecisionEval::Ambiguous { .. } => {}
            }
        }
    }
    for nd in &new.decisions {
        if !matched_new.contains(&nd.ident) {
            out.push(CompatChange {
                code: "BC0204",
                impact: Impact::Compatible,
                subject: nd.name.clone(),
                message: format!("{} `{}`", lang.t("new decision table added:", "新しい判定表が追加されました:"), nd.name),
                old_line: None,
                new_line: Some(nd.line),
                detail: None,
                help: None,
            });
        }
    }
}

fn find_matching_machine<'a>(new: &'a Spec, old_m: &Machine) -> Option<&'a Machine> {
    new.machines
        .iter()
        .find(|m| m.ident == old_m.ident)
        .or_else(|| new.machines.iter().find(|m| contract::norm(&m.name) == contract::norm(&old_m.name)))
        .or_else(|| {
            old_m
                .requirement
                .as_deref()
                .and_then(|r| new.machines.iter().find(|m| m.requirement.as_deref() == Some(r)))
        })
}

fn state_label(m: &Machine, ident: &str) -> String {
    m.states
        .iter()
        .find(|v| v.ident == ident)
        .map(|v| v.label.clone())
        .unwrap_or_else(|| ident.to_string())
}

fn compare_machines(old: &Spec, new: &Spec, lang: Lang, out: &mut Vec<CompatChange>) {
    let mut matched_new = HashSet::new();
    for om in &old.machines {
        let Some(nm) = find_matching_machine(new, om) else {
            out.push(CompatChange {
                code: "BC0301",
                impact: Impact::Breaking,
                subject: om.name.clone(),
                message: format!("{} `{}`", lang.t("state machine removed:", "状態遷移が削除されました:"), om.name),
                old_line: Some(om.line),
                new_line: None,
                detail: None,
                help: None,
            });
            continue;
        };
        matched_new.insert(nm.ident.clone());
        if om.initial != nm.initial {
            out.push(CompatChange {
                code: "BC0302",
                impact: Impact::Breaking,
                subject: om.name.clone(),
                message: format!(
                    "{} `{}` (`{}` → `{}`)",
                    lang.t("initial state changed in", "初期状態が変更されました:"),
                    om.name,
                    om.initial.as_deref().map(|s| state_label(om, s)).unwrap_or_else(|| "-".into()),
                    nm.initial.as_deref().map(|s| state_label(nm, s)).unwrap_or_else(|| "-".into()),
                ),
                old_line: Some(om.line),
                new_line: Some(nm.line),
                detail: None,
                help: None,
            });
        }
        for os in &om.states {
            let exists = nm
                .states
                .iter()
                .any(|ns| ns.ident == os.ident || contract::norm(&ns.label) == contract::norm(&os.label));
            if !exists {
                out.push(CompatChange {
                    code: "BC0303",
                    impact: Impact::Breaking,
                    subject: om.name.clone(),
                    message: format!("{} `{}` (`{}`)", lang.t("state removed from", "状態が削除されました:"), om.name, os.label),
                    old_line: Some(om.line),
                    new_line: Some(nm.line),
                    detail: None,
                    help: None,
                });
            }
        }
        for ot in &om.transitions {
            let from_l = state_label(om, &ot.from);
            let to_l = state_label(om, &ot.to);
            let same_edge = nm.transitions.iter().any(|nt| {
                (nt.from == ot.from || contract::norm(&state_label(nm, &nt.from)) == contract::norm(&from_l))
                    && (nt.event_ident == ot.event_ident || contract::norm(&nt.event) == contract::norm(&ot.event))
                    && (nt.to == ot.to || contract::norm(&state_label(nm, &nt.to)) == contract::norm(&to_l))
            });
            if !same_edge {
                let retargeted = nm.transitions.iter().find(|nt| {
                    (nt.from == ot.from || contract::norm(&state_label(nm, &nt.from)) == contract::norm(&from_l))
                        && (nt.event_ident == ot.event_ident || contract::norm(&nt.event) == contract::norm(&ot.event))
                });
                let msg = match retargeted {
                    Some(nt) => format!(
                        "{} `{}` (`{from_l}` --`{}`--> `{to_l}` → `{}`)",
                        lang.t("transition target changed in", "遷移先が変更されました:"),
                        om.name,
                        ot.event,
                        state_label(nm, &nt.to)
                    ),
                    None => format!(
                        "{} `{}` (`{from_l}` --`{}`--> `{to_l}`)",
                        lang.t("transition removed from", "遷移が削除されました:"),
                        om.name,
                        ot.event
                    ),
                };
                out.push(CompatChange {
                    code: "BC0304",
                    impact: Impact::Breaking,
                    subject: om.name.clone(),
                    message: msg,
                    old_line: Some(ot.line),
                    new_line: retargeted.map(|nt| nt.line).or(Some(nm.line)),
                    detail: None,
                    help: None,
                });
            }
        }
        for term in &om.terminal {
            let tl = state_label(om, term);
            let kept = nm
                .terminal
                .iter()
                .any(|t| t == term || contract::norm(&state_label(nm, t)) == contract::norm(&tl));
            if !kept {
                out.push(CompatChange {
                    code: "BC0305",
                    impact: Impact::Breaking,
                    subject: om.name.clone(),
                    message: format!("{} `{}` (`{tl}`)", lang.t("terminal state removed from", "終了状態が解除されました:"), om.name),
                    old_line: Some(om.line),
                    new_line: Some(nm.line),
                    detail: None,
                    help: None,
                });
            }
        }
        for nt in &nm.transitions {
            let from_l = state_label(nm, &nt.from);
            let to_l = state_label(nm, &nt.to);
            let existed = om.transitions.iter().any(|ot| {
                (ot.from == nt.from || contract::norm(&state_label(om, &ot.from)) == contract::norm(&from_l))
                    && (ot.event_ident == nt.event_ident || contract::norm(&ot.event) == contract::norm(&nt.event))
                    && (ot.to == nt.to || contract::norm(&state_label(om, &ot.to)) == contract::norm(&to_l))
            });
            if !existed {
                out.push(CompatChange {
                    code: "BC0306",
                    impact: Impact::Compatible,
                    subject: nm.name.clone(),
                    message: format!(
                        "{} `{}` (`{from_l}` --`{}`--> `{to_l}`)",
                        lang.t("transition added to", "遷移が追加されました:"),
                        nm.name,
                        nt.event
                    ),
                    old_line: None,
                    new_line: Some(nt.line),
                    detail: None,
                    help: None,
                });
            }
        }
    }
    for nm in &new.machines {
        if !matched_new.contains(&nm.ident) {
            out.push(CompatChange {
                code: "BC0306",
                impact: Impact::Compatible,
                subject: nm.name.clone(),
                message: format!("{} `{}`", lang.t("new state machine added:", "新しい状態遷移が追加されました:"), nm.name),
                old_line: None,
                new_line: Some(nm.line),
                detail: None,
                help: None,
            });
        }
    }
}

fn grouped_bounds(spec: &Spec) -> BTreeMap<String, (String, String, Option<Bound>, Option<Bound>, usize)> {
    let mut map: BTreeMap<String, (String, String, Option<Bound>, Option<Bound>, usize)> = BTreeMap::new();
    for c in &spec.constraints {
        let fam = c.unit.as_deref().map(|u| constraint::unit_family(u).0).unwrap_or_default();
        let key = contract::norm(&c.subject);
        let (lo, hi) = constraint::canonical(c);
        let entry = map.entry(key).or_insert_with(|| (c.subject.clone(), fam.clone(), None, None, c.line));
        if let Some(b) = lo {
            let tighter = match &entry.2 {
                None => true,
                Some(prev) => b.value > prev.value || (b.value == prev.value && !b.inclusive && prev.inclusive),
            };
            if tighter {
                entry.2 = Some(b);
            }
        }
        if let Some(b) = hi {
            let tighter = match &entry.3 {
                None => true,
                Some(prev) => b.value < prev.value || (b.value == prev.value && !b.inclusive && prev.inclusive),
            };
            if tighter {
                entry.3 = Some(b);
            }
        }
    }
    map
}

fn fmt_bounds(lo: &Option<Bound>, hi: &Option<Bound>, unit: &str) -> String {
    let fmt_n = |v: f64| {
        if v.fract() == 0.0 {
            format!("{}", v as i64)
        } else {
            format!("{v}")
        }
    };
    let u = if unit.is_empty() { String::new() } else { format!(" {unit}") };
    match (lo, hi) {
        (Some(a), Some(b)) => format!(
            "{} {}{} and {} {}{}",
            if a.inclusive { ">=" } else { ">" },
            fmt_n(a.value),
            u,
            if b.inclusive { "<=" } else { "<" },
            fmt_n(b.value),
            u
        ),
        (Some(a), None) => format!("{} {}{}", if a.inclusive { ">=" } else { ">" }, fmt_n(a.value), u),
        (None, Some(b)) => format!("{} {}{}", if b.inclusive { "<=" } else { "<" }, fmt_n(b.value), u),
        (None, None) => "-".to_string(),
    }
}

fn compare_constraints(old: &Spec, new: &Spec, lang: Lang, out: &mut Vec<CompatChange>) {
    let ob = grouped_bounds(old);
    let nb = grouped_bounds(new);
    for (k, (subj, ofam, olo, ohi, oline)) in &ob {
        let Some((_, nfam, nlo, nhi, nline)) = nb.get(k) else {
            out.push(CompatChange {
                code: "BC0403",
                impact: Impact::Warning,
                subject: subj.clone(),
                message: format!("{} `{subj}`", lang.t("numeric constraint removed:", "数値制約が削除されました:")),
                old_line: Some(*oline),
                new_line: None,
                detail: None,
                help: None,
            });
            continue;
        };
        if !ofam.is_empty() && !nfam.is_empty() && ofam != nfam {
            out.push(CompatChange {
                code: "BC0402",
                impact: Impact::Breaking,
                subject: subj.clone(),
                message: format!(
                    "{} `{subj}` (`{ofam}` → `{nfam}`)",
                    lang.t("numeric constraint unit family changed:", "数値制約の単位系が変わりました:")
                ),
                old_line: Some(*oline),
                new_line: Some(*nline),
                detail: None,
                help: None,
            });
            continue;
        }
        let tightened_lo = match (olo, nlo) {
            (None, Some(_)) => true,
            (Some(a), Some(b)) => b.value > a.value || (b.value == a.value && !b.inclusive && a.inclusive),
            _ => false,
        };
        let tightened_hi = match (ohi, nhi) {
            (None, Some(_)) => true,
            (Some(a), Some(b)) => b.value < a.value || (b.value == a.value && !b.inclusive && a.inclusive),
            _ => false,
        };
        if tightened_lo || tightened_hi {
            let unit = if !nfam.is_empty() { nfam.as_str() } else { ofam.as_str() };
            out.push(CompatChange {
                code: "BC0401",
                impact: Impact::Breaking,
                subject: subj.clone(),
                message: format!(
                    "{} `{subj}` ({} → {})",
                    lang.t("numeric constraint tightened:", "数値制約が厳格化されました:"),
                    fmt_bounds(olo, ohi, unit),
                    fmt_bounds(nlo, nhi, unit),
                ),
                old_line: Some(*oline),
                new_line: Some(*nline),
                detail: Some(
                    lang.t(
                        "values accepted under the old spec may now fail validation",
                        "旧仕様で許容されていた値が新仕様で拒否される可能性があります",
                    )
                    .into(),
                ),
                help: None,
            });
        }
    }
}

fn compare_requirements(old: &Spec, new: &Spec, lang: Lang, out: &mut Vec<CompatChange>) {
    let new_map: BTreeMap<&str, &Requirement> = new.requirements.iter().map(|r| (r.id.as_str(), r)).collect();
    let old_ids: HashSet<&str> = old.requirements.iter().map(|r| r.id.as_str()).collect();

    for or in &old.requirements {
        let Some(nr) = new_map.get(or.id.as_str()) else {
            if or.strength.is_some_and(Strength::is_mandatory) {
                out.push(CompatChange {
                    code: "BC0501",
                    impact: Impact::Breaking,
                    subject: or.id.clone(),
                    message: format!("{} `{}`", lang.t("mandatory requirement removed:", "必須要件が削除されました:"), or.id),
                    old_line: Some(or.line),
                    new_line: None,
                    detail: None,
                    help: None,
                });
            } else {
                out.push(CompatChange {
                    code: "BC0504",
                    impact: Impact::Warning,
                    subject: or.id.clone(),
                    message: format!(
                        "{} `{}`",
                        lang.t("optional/recommended requirement removed:", "任意/推奨要件が削除されました:"),
                        or.id
                    ),
                    old_line: Some(or.line),
                    new_line: None,
                    detail: None,
                    help: None,
                });
            }
            continue;
        };
        if let (Some(os), Some(ns)) = (or.strength, nr.strength) {
            if os != ns {
                if os.is_negative() != ns.is_negative() {
                    out.push(CompatChange {
                        code: "BC0502",
                        impact: Impact::Breaking,
                        subject: or.id.clone(),
                        message: format!(
                            "{} `{}` ({} → {})",
                            lang.t("requirement polarity flipped:", "要件の肯定/禁止が反転しました:"),
                            or.id,
                            os.keyword(),
                            ns.keyword()
                        ),
                        old_line: Some(or.line),
                        new_line: Some(nr.line),
                        detail: None,
                        help: None,
                    });
                } else if !os.is_mandatory() && ns.is_mandatory() {
                    out.push(CompatChange {
                        code: "BC0503",
                        impact: Impact::Breaking,
                        subject: or.id.clone(),
                        message: format!(
                            "{} `{}` ({} → {})",
                            lang.t("requirement strengthened to mandatory:", "要件が必須に厳格化されました:"),
                            or.id,
                            os.keyword(),
                            ns.keyword()
                        ),
                        old_line: Some(or.line),
                        new_line: Some(nr.line),
                        detail: None,
                        help: None,
                    });
                } else if os.is_mandatory() && !ns.is_mandatory() {
                    out.push(CompatChange {
                        code: "BC0504",
                        impact: Impact::Warning,
                        subject: or.id.clone(),
                        message: format!(
                            "{} `{}` ({} → {})",
                            lang.t("mandatory requirement weakened:", "必須要件が緩和されました:"),
                            or.id,
                            os.keyword(),
                            ns.keyword()
                        ),
                        old_line: Some(or.line),
                        new_line: Some(nr.line),
                        detail: None,
                        help: None,
                    });
                }
            }
        }
    }
    for nr in &new.requirements {
        if !old_ids.contains(nr.id.as_str()) {
            out.push(CompatChange {
                code: "BC0505",
                impact: Impact::Compatible,
                subject: nr.id.clone(),
                message: format!(
                    "{} `{}` [{}]",
                    lang.t("new requirement added:", "新しい要件が追加されました:"),
                    nr.id,
                    crate::extract::strength_label(nr.strength)
                ),
                old_line: None,
                new_line: Some(nr.line),
                detail: None,
                help: None,
            });
        }
    }
}

// ---- Reporters ---------------------------------------------------------

pub fn render_human(r: &CompatReport, color: bool, lang: Lang) -> String {
    let paint = |code: &str, s: &str| {
        if color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    };
    let mut out = String::new();
    out.push_str(&format!("{} {} → {}\n\n", paint("1", "compat"), r.old_path, r.new_path));
    for c in &r.changes {
        let tag = match c.impact {
            Impact::Breaking => paint("1;31", &format!("breaking[{}]", c.code)),
            Impact::Warning => paint("1;33", &format!("warning[{}]", c.code)),
            Impact::Compatible => paint("1;32", &format!("compatible[{}]", c.code)),
        };
        let loc = match (c.old_line, c.new_line) {
            (Some(a), Some(b)) => format!(" (L{a} → L{b})"),
            (Some(a), None) => format!(" (old L{a})"),
            (None, Some(b)) => format!(" (new L{b})"),
            (None, None) => String::new(),
        };
        out.push_str(&format!("{tag}: {}{}\n", paint("1", &c.message), paint("2", &loc)));
        if let Some(d) = &c.detail {
            out.push_str(&format!("  {} {d}\n", paint("1;34", "= note:")));
        }
        if let Some(h) = &c.help {
            out.push_str(&format!("  {} {h}\n", paint("1;34", "= help:")));
        }
    }
    if !r.changes.is_empty() {
        out.push('\n');
    }
    let verdict = if r.compatible {
        paint("1;32", &format!("✓ {}", lang.t("BACKWARD COMPATIBLE", "後方互換あり")))
    } else {
        paint(
            "1;31",
            &format!(
                "✗ {} ({} {})",
                lang.t("BREAKING CHANGES", "破壊的変更あり"),
                r.breaking,
                lang.t("breaking", "件")
            ),
        )
    };
    out.push_str(&format!(
        "{verdict} {}\n",
        paint(
            "2",
            &format!(
                "· {} {} · {} {}",
                r.warnings,
                lang.t("warnings", "警告"),
                r.additive,
                lang.t("compatible additions", "互換な追加")
            )
        )
    ));
    out
}

pub fn render_agent(r: &CompatReport, lang: Lang) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "rubicon compat: {} ({} → {}) — {} breaking, {} warnings, {} compatible\n",
        if r.compatible { "COMPATIBLE" } else { "BREAKING" },
        r.old_path,
        r.new_path,
        r.breaking,
        r.warnings,
        r.additive
    ));
    let mut idx = 0usize;
    for c in r.changes.iter().filter(|c| c.impact != Impact::Compatible) {
        idx += 1;
        let line = c.new_line.or(c.old_line).unwrap_or(1);
        out.push_str(&format!("{idx}. {}:{} {} [{}] {}\n", r.new_path, line, c.code, c.impact.label(), c.message));
        if let Some(d) = &c.detail {
            out.push_str(&format!("   note: {d}\n"));
        }
        if let Some(h) = &c.help {
            out.push_str(&format!("   fix: {h}\n"));
        }
    }
    if idx == 0 {
        out.push_str(lang.t("No breaking changes or warnings.\n", "破壊的変更・警告はありません。\n"));
    }
    out
}

pub fn render_github(r: &CompatReport) -> String {
    let mut out = String::new();
    for c in &r.changes {
        let level = match c.impact {
            Impact::Breaking => "error",
            Impact::Warning => "warning",
            Impact::Compatible => "notice",
        };
        let line = c.new_line.or(c.old_line).unwrap_or(1);
        out.push_str(&format!(
            "::{level} file={},line={},title={}::{}\n",
            r.new_path,
            line,
            c.code,
            c.message.replace('\n', "%0A")
        ));
    }
    out
}

pub fn render_markdown(r: &CompatReport, lang: Lang) -> String {
    let mut out = String::new();
    let badge = if r.compatible {
        lang.t("✅ Backward compatible", "✅ 後方互換あり")
    } else {
        lang.t("❌ Breaking changes detected", "❌ 破壊的変更を検出")
    };
    out.push_str(&format!("## Spec Compatibility: {badge}\n\n"));
    out.push_str(&format!(
        "`{}` → `{}` ({} breaking, {} warnings, {} compatible)\n\n",
        r.old_path, r.new_path, r.breaking, r.warnings, r.additive
    ));
    if !r.changes.is_empty() {
        out.push_str("| Impact | Code | Subject | Change |\n|---|---|---|---|\n");
        for c in &r.changes {
            let icon = match c.impact {
                Impact::Breaking => "BREAKING",
                Impact::Warning => "WARNING",
                Impact::Compatible => "COMPATIBLE",
            };
            out.push_str(&format!(
                "| {icon} | `{}` | `{}` | {} |\n",
                c.code,
                c.subject.replace('|', "\\|"),
                c.message.replace('|', "\\|")
            ));
        }
    }
    out
}

pub fn render_json(r: &CompatReport) -> JsonValue {
    json!(r)
}
