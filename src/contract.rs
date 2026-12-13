//! Formal contract evaluator and Gherkin-vs-model example cross-validator.
//!
//! Combines `specmatic`'s `examples validate` philosophy with `cucumber/gherkin`'s
//! `Scenario Outline` / `Examples` tables: every concrete example written in a
//! Markdown or Gherkin spec is checked against the spec's proved decision tables,
//! state machines, and declared type domains.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value as JsonValue};

use crate::diag::{Diagnostic, Lang};
use crate::extract::cells;
use crate::gherkin;
use crate::ir::*;
use crate::lint;
use crate::text::nfkc;

// ---- Concrete values & domains -----------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Value {
    Int(i64),
    Bool(bool),
    Enum { label: String, ident: String },
    Str(String),
}

impl Value {
    pub fn display_label(&self) -> String {
        match self {
            Value::Int(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Enum { label, .. } => label.clone(),
            Value::Str(s) => s.clone(),
        }
    }

    pub fn display_ident(&self) -> String {
        match self {
            Value::Int(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Enum { ident, .. } => ident.clone(),
            Value::Str(s) => s.clone(),
        }
    }

    pub fn to_json(&self) -> JsonValue {
        match self {
            Value::Int(n) => json!(n),
            Value::Bool(b) => json!(b),
            Value::Enum { ident, .. } => json!(ident),
            Value::Str(s) => json!(s),
        }
    }

    pub fn matches_pattern(&self, pat: &Pattern) -> bool {
        match pat {
            Pattern::Any => true,
            Pattern::Int { value } => matches!(self, Value::Int(n) if n == value),
            Pattern::Bool { value } => matches!(self, Value::Bool(b) if b == value),
            Pattern::Enum { ident, label } => matches!(
                self,
                Value::Enum { ident: vi, label: vl } if vi == ident || norm(vl) == norm(label)
            ),
            Pattern::Str { value } => matches!(self, Value::Str(s) if s == value),
            Pattern::Range { min, max } => match self {
                Value::Int(n) => min.is_none_or(|lo| *n >= lo) && max.is_none_or(|hi| *n <= hi),
                _ => false,
            },
            Pattern::Alt { of } => of.iter().any(|p| self.matches_pattern(p)),
            Pattern::Expr { .. } => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Domain {
    Enum(Vec<Variant>),
    Int { min: Option<i64>, max: Option<i64> },
    Bool,
    Str,
}

impl Domain {
    pub fn contains(&self, val: &Value) -> bool {
        match (self, val) {
            (Domain::Enum(vs), Value::Enum { ident, label }) => vs.iter().any(|v| v.ident == *ident || norm(&v.label) == norm(label)),
            (Domain::Int { min, max }, Value::Int(n)) => min.is_none_or(|lo| *n >= lo) && max.is_none_or(|hi| *n <= hi),
            (Domain::Bool, Value::Bool(_)) => true,
            (Domain::Str, Value::Str(_)) => true,
            _ => false,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Domain::Enum(vs) => vs.iter().map(|v| v.label.as_str()).collect::<Vec<_>>().join(" | "),
            Domain::Int { min: Some(a), max: Some(b) } => format!("{a}..={b}"),
            Domain::Int { min: Some(a), max: None } => format!(">= {a}"),
            Domain::Int { min: None, max: Some(b) } => format!("<= {b}"),
            Domain::Int { min: None, max: None } => "Int".to_string(),
            Domain::Bool => "Bool".to_string(),
            Domain::Str => "Str".to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DomainViolation {
    UnknownVariant {
        raw: String,
        variants: Vec<String>,
        suggestion: Option<String>,
    },
    OutOfRange {
        raw: String,
        value: i64,
        min: Option<i64>,
        max: Option<i64>,
    },
    TypeMismatch {
        raw: String,
        expected: &'static str,
    },
}

pub fn norm(s: &str) -> String {
    nfkc(s)
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
        .collect()
}

/// Resolve a meta-lang type expression (`Plan`, `Int where self >= 0 and self <= 999`,
/// `Bool`, `Str`) against the spec's declared/inferred `TypeDef`s.
pub fn resolve_domain(ty: &str, types: &[TypeDef]) -> Domain {
    let t = ty.trim();
    if t == "Bool" {
        return Domain::Bool;
    }
    if t == "Str" {
        return Domain::Str;
    }
    if t == "Int" {
        return Domain::Int { min: None, max: None };
    }
    if let Some(rest) = t.strip_prefix("Int where ") {
        let mut min = None;
        let mut max = None;
        for part in rest.split(" and ") {
            let p = part.trim();
            if let Some(v) = p.strip_prefix("self >=") {
                if let Ok(n) = v.trim().parse::<i64>() {
                    min = Some(n);
                }
            } else if let Some(v) = p.strip_prefix("self >") {
                if let Ok(n) = v.trim().parse::<i64>() {
                    min = n.checked_add(1);
                }
            } else if let Some(v) = p.strip_prefix("self <=") {
                if let Ok(n) = v.trim().parse::<i64>() {
                    max = Some(n);
                }
            } else if let Some(v) = p.strip_prefix("self <") {
                if let Ok(n) = v.trim().parse::<i64>() {
                    max = n.checked_sub(1);
                }
            }
        }
        return Domain::Int { min, max };
    }
    if let Some(td) = types.iter().find(|td| td.ident == t || norm(&td.name) == norm(t)) {
        return match &td.kind {
            TypeKind::Enum { variants } => Domain::Enum(variants.clone()),
            TypeKind::Int { min, max } => Domain::Int { min: *min, max: *max },
            TypeKind::Bool => Domain::Bool,
        };
    }
    Domain::Str
}

/// Parse an example cell string against a `Domain`, validating membership and bounds.
pub fn parse_value(raw: &str, domain: &Domain) -> Result<Value, DomainViolation> {
    let trimmed = raw.trim().trim_matches('`');
    match domain {
        Domain::Int { min, max } => {
            let mut unit = None;
            match cells::parse_numeric(trimmed, &mut unit) {
                Some(cells::RawPat::Int(n)) => {
                    if min.is_some_and(|lo| n < lo) || max.is_some_and(|hi| n > hi) {
                        Err(DomainViolation::OutOfRange {
                            raw: trimmed.to_string(),
                            value: n,
                            min: *min,
                            max: *max,
                        })
                    } else {
                        Ok(Value::Int(n))
                    }
                }
                _ => Err(DomainViolation::TypeMismatch {
                    raw: trimmed.to_string(),
                    expected: "integer",
                }),
            }
        }
        Domain::Bool => match cells::bool_word(trimmed) {
            Some(b) => Ok(Value::Bool(b)),
            None => Err(DomainViolation::TypeMismatch {
                raw: trimmed.to_string(),
                expected: "boolean",
            }),
        },
        Domain::Enum(variants) => {
            let (label, alias) = crate::ident::split_alias(trimmed);
            let n = norm(&label);
            if let Some(v) = variants
                .iter()
                .find(|v| norm(&v.label) == n || norm(&v.ident) == n)
                .or_else(|| alias.as_deref().and_then(|a| variants.iter().find(|v| norm(&v.ident) == norm(a))))
            {
                Ok(Value::Enum {
                    label: v.label.clone(),
                    ident: v.ident.clone(),
                })
            } else {
                let cands: Vec<&str> = variants.iter().map(|v| v.label.as_str()).collect();
                let suggestion = lint::suggest(trimmed, &cands).map(str::to_string);
                Err(DomainViolation::UnknownVariant {
                    raw: trimmed.to_string(),
                    variants: variants.iter().map(|v| v.label.clone()).collect(),
                    suggestion,
                })
            }
        }
        Domain::Str => {
            let s = if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
                &trimmed[1..trimmed.len() - 1]
            } else {
                trimmed
            };
            Ok(Value::Str(s.to_string()))
        }
    }
}

// ---- Decision Table Evaluation -----------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecisionEval {
    /// Matched a unique row (or the first row under `first_match`).
    Matched { row_index: usize, line: usize, outputs: Vec<Value> },
    /// Multiple rows matched with differing outputs under `disjoint` policy.
    Ambiguous { rows: Vec<usize> },
    /// No row matched the input tuple.
    Uncovered,
}

fn cell_to_value(cell: &Cell) -> Option<Value> {
    match &cell.pattern {
        Pattern::Int { value } => Some(Value::Int(*value)),
        Pattern::Bool { value } => Some(Value::Bool(*value)),
        Pattern::Enum { label, ident } => Some(Value::Enum {
            label: label.clone(),
            ident: ident.clone(),
        }),
        Pattern::Str { value } => Some(Value::Str(value.clone())),
        _ => None,
    }
}

/// Evaluate a decision table on a concrete input tuple.
pub fn eval_decision(d: &Decision, inputs: &[Value]) -> DecisionEval {
    if inputs.len() != d.inputs.len() {
        return DecisionEval::Uncovered;
    }
    let mut matched: Vec<(usize, usize, Vec<Value>)> = Vec::new();
    for (ri, row) in d.rows.iter().enumerate() {
        if row.inputs.len() != inputs.len() {
            continue;
        }
        if inputs.iter().zip(row.inputs.iter()).all(|(v, c)| v.matches_pattern(&c.pattern)) {
            let Some(outs) = row.outputs.iter().map(cell_to_value).collect::<Option<Vec<_>>>() else {
                continue;
            };
            if d.policy == "first_match" {
                return DecisionEval::Matched {
                    row_index: ri,
                    line: row.line,
                    outputs: outs,
                };
            }
            matched.push((ri, row.line, outs));
        }
    }
    match matched.len() {
        0 => DecisionEval::Uncovered,
        1 => {
            let (row_index, line, outputs) = matched.into_iter().next().unwrap();
            DecisionEval::Matched { row_index, line, outputs }
        }
        _ => {
            let first_out = &matched[0].2;
            if matched.iter().all(|(_, _, o)| o == first_out) {
                let (row_index, line, outputs) = matched.into_iter().next().unwrap();
                DecisionEval::Matched { row_index, line, outputs }
            } else {
                DecisionEval::Ambiguous {
                    rows: matched.into_iter().map(|(i, _, _)| i).collect(),
                }
            }
        }
    }
}

// ---- Gherkin & Specmatic Example Cross-Validation (`RB0803`–`RB0807`) ---

const COMMENT_COLUMNS: &[&str] = &[
    "description",
    "desc",
    "note",
    "notes",
    "comment",
    "comments",
    "case",
    "caseid",
    "reason",
    "remark",
    "remarks",
    "説明",
    "備考",
    "注記",
    "メモ",
    "ケース",
    "理由",
];

fn is_comment_column(name: &str) -> bool {
    COMMENT_COLUMNS.contains(&norm(name).as_str())
}

fn find_header_index(headers: &[String], col: &Column) -> Option<usize> {
    let ln = norm(&col.label);
    let idn = norm(&col.ident);
    headers.iter().position(|h| {
        let hn = norm(h);
        hn == ln || hn == idn
    })
}

fn match_decision_for_examples<'a>(spec: &'a Spec, sc: &Scenario, headers: &[String]) -> Option<(&'a Decision, Vec<usize>, Vec<usize>)> {
    // Prefer decisions linked to the scenario's requirement.
    let mut candidates: Vec<&Decision> = Vec::new();
    if let Some(rid) = &sc.requirement {
        for d in &spec.decisions {
            if d.requirement.as_deref() == Some(rid.as_str()) {
                candidates.push(d);
            }
        }
    }
    for d in &spec.decisions {
        if !candidates.iter().any(|c| c.ident == d.ident && c.line == d.line) {
            candidates.push(d);
        }
    }
    for d in candidates {
        if d.inputs.is_empty() || d.outputs.is_empty() {
            continue;
        }
        let in_idxs: Option<Vec<usize>> = d.inputs.iter().map(|c| find_header_index(headers, c)).collect();
        let out_idxs: Option<Vec<usize>> = d.outputs.iter().map(|c| find_header_index(headers, c)).collect();
        if let (Some(ins), Some(outs)) = (in_idxs, out_idxs) {
            // Ensure input and output indices are distinct.
            let mut all = ins.clone();
            all.extend(&outs);
            let uniq: HashSet<usize> = all.iter().copied().collect();
            if uniq.len() == all.len() {
                return Some((d, ins, outs));
            }
        }
    }
    None
}

fn match_machine_for_examples<'a>(spec: &'a Spec, sc: &Scenario, headers: &[String]) -> Option<(&'a Machine, usize, usize, usize)> {
    const FROM_K: &[&str] = &["from", "current", "currentstate", "state", "source", "現在の状態", "遷移元", "元の状態", "状態"];
    const EV_K: &[&str] = &["event", "trigger", "action", "command", "イベント", "操作", "トリガー", "契機"];
    const TO_K: &[&str] = &["to", "next", "nextstate", "target", "expectedstate", "次の状態", "遷移先", "遷移後の状態"];

    let find_any = |words: &[&str]| headers.iter().position(|h| words.contains(&norm(h).as_str()));
    let to = find_any(TO_K)?;
    let from = headers.iter().enumerate().position(|(i, h)| i != to && FROM_K.contains(&norm(h).as_str()))?;
    let event = headers
        .iter()
        .enumerate()
        .position(|(i, h)| i != to && i != from && EV_K.contains(&norm(h).as_str()))?;

    if let Some(rid) = &sc.requirement {
        if let Some(m) = spec.machines.iter().find(|m| m.requirement.as_deref() == Some(rid.as_str())) {
            return Some((m, from, event, to));
        }
    }
    if spec.machines.len() == 1 {
        return Some((&spec.machines[0], from, event, to));
    }
    None
}

fn resolve_state<'a>(m: &'a Machine, raw: &str) -> Option<&'a Variant> {
    let n = norm(raw);
    m.states.iter().find(|v| norm(&v.label) == n || norm(&v.ident) == n)
}

/// Run Gherkin structural checks (`RB0803`–`RB0805`) and Specmatic-style
/// formal contract example validation (`RB0806`–`RB0807`).
pub fn validate_scenarios(spec: &Spec, lang: Lang) -> Vec<Diagnostic> {
    let mut diags = Vec::new();

    // RB0805: Duplicate scenario names in the same feature / rule.
    let mut seen_names: HashMap<(Option<String>, String), usize> = HashMap::new();
    for s in &spec.scenarios {
        if let Some(name) = &s.name {
            let key = (s.rule.clone(), norm(name));
            if let Some(&first_line) = seen_names.get(&key) {
                diags.push(
                    Diagnostic::warning(
                        "RB0805",
                        s.line,
                        format!(
                            "{} `{name}`",
                            lang.t("duplicate scenario name in the same scope:", "同じスコープに同名のシナリオがあります:")
                        ),
                    )
                    .req(s.requirement.as_deref())
                    .related(first_line, lang.t("first scenario here", "最初のシナリオ"))
                    .help(lang.t(
                        "give each scenario a distinct name so reports and traces stay unambiguous",
                        "レポートやトレースが一意になるよう、シナリオごとに異なる名前を付けてください",
                    )),
                );
            } else {
                seen_names.insert(key, s.line);
            }
        }
        // Validate tags on scenario and examples.
        for tag in &s.tags {
            if !gherkin::is_valid_tag(tag) {
                diags.push(
                    Diagnostic::warning(
                        "RB0805",
                        s.line,
                        format!("{} `{tag}`", lang.t("malformed Gherkin tag:", "不正な Gherkin タグです:")),
                    )
                    .req(s.requirement.as_deref()),
                );
            }
        }
    }

    for s in &spec.scenarios {
        let sc_name = s.name.clone().unwrap_or_else(|| lang.t("scenario", "シナリオ").to_string());

        // RB0803: Scenario Outline must have Examples with at least one row.
        if s.outline {
            if s.examples.is_empty() {
                diags.push(
                    Diagnostic::error(
                        "RB0803",
                        s.line,
                        format!(
                            "{} `{sc_name}`",
                            lang.t(
                                "Scenario Outline has no Examples table:",
                                "シナリオアウトラインに Examples（例）の表がありません:"
                            )
                        ),
                    )
                    .req(s.requirement.as_deref())
                    .help(lang.t(
                        "add an `Examples:` table with parameter columns and at least one data row",
                        "パラメータ列と1行以上のデータを持つ `Examples:`（例:）表を追加してください",
                    )),
                );
            } else {
                for ex in &s.examples {
                    if ex.rows.is_empty() {
                        diags.push(
                            Diagnostic::error(
                                "RB0803",
                                ex.line,
                                format!(
                                    "{} `{sc_name}`",
                                    lang.t("Examples table has no data rows:", "Examples（例）の表にデータ行がありません:")
                                ),
                            )
                            .req(s.requirement.as_deref())
                            .help(lang.t(
                                "add at least one concrete example row under the header",
                                "ヘッダの下に具体的な例を1行以上追加してください",
                            )),
                        );
                    }
                }
            }
        }

        // RB0804: Scenario Outline `<placeholder>` vs `Examples` columns.
        if s.outline && !s.examples.is_empty() {
            let mut used: Vec<String> = Vec::new();
            if let Some(n) = &s.name {
                for ph in gherkin::placeholders(n) {
                    if !used.contains(&ph) {
                        used.push(ph);
                    }
                }
            }
            for step in s.given.iter().chain(s.when.iter()).chain(s.then.iter()) {
                for ph in gherkin::placeholders(step) {
                    if !used.contains(&ph) {
                        used.push(ph);
                    }
                }
            }
            for dt in &s.data_tables {
                for r in &dt.rows {
                    for c in r {
                        for ph in gherkin::placeholders(c) {
                            if !used.contains(&ph) {
                                used.push(ph);
                            }
                        }
                    }
                }
            }
            for ds in &s.doc_strings {
                for ph in gherkin::placeholders(&ds.content) {
                    if !used.contains(&ph) {
                        used.push(ph);
                    }
                }
            }

            for ex in &s.examples {
                if ex.headers.is_empty() {
                    continue;
                }
                let header_refs: Vec<&str> = ex.headers.iter().map(String::as_str).collect();
                for ph in &used {
                    if !ex.headers.iter().any(|h| h == ph) {
                        let mut diag = Diagnostic::error(
                            "RB0804",
                            ex.line,
                            format!(
                                "{} `<{ph}>` ({sc_name})",
                                lang.t(
                                    "placeholder is not defined in Examples header:",
                                    "プレースホルダが Examples のヘッダに定義されていません:"
                                )
                            ),
                        )
                        .req(s.requirement.as_deref())
                        .related(s.line, lang.t("Scenario Outline defined here", "シナリオアウトラインの定義"));
                        if let Some(sug) = lint::suggest(ph, &header_refs) {
                            diag = diag.help(format!("{} `<{sug}>`?", lang.t("did you mean", "もしかして")));
                        } else {
                            diag = diag.help(lang.t(
                                "add a column with this exact name to the Examples table, or fix the placeholder",
                                "同じ名前の列を Examples 表に追加するか、プレースホルダを修正してください",
                            ));
                        }
                        diags.push(diag);
                    }
                }
                for h in &ex.headers {
                    if !used.contains(h) && !is_comment_column(h) {
                        diags.push(
                            Diagnostic::warning(
                                "RB0804",
                                ex.line,
                                format!(
                                    "{} `{h}` ({sc_name})",
                                    lang.t(
                                        "Examples column is never referenced as a `<placeholder>`:",
                                        "Examples の列が `<プレースホルダ>` として一度も参照されていません:"
                                    )
                                ),
                            )
                            .req(s.requirement.as_deref())
                            .help(lang.t(
                                "reference it in a step as `<column>`, remove it, or name it `description`/`notes`",
                                "ステップ内で `<列名>` として参照するか、不要なら削除してください",
                            )),
                        );
                    }
                }
            }
        }

        // RB0806 & RB0807: Cross-validate Examples against formal Decision Tables,
        // State Machines, and declared Types.
        for ex in &s.examples {
            if ex.headers.is_empty() || ex.rows.is_empty() {
                continue;
            }
            let is_neg = s.is_negative_tagged() || ex.tags.iter().any(|t| is_negative_tag(t));

            if let Some((decision, in_idxs, out_idxs)) = match_decision_for_examples(spec, s, &ex.headers) {
                validate_examples_against_decision(spec, s, ex, decision, &in_idxs, &out_idxs, is_neg, lang, &mut diags);
                continue;
            }
            if let Some((machine, from_i, ev_i, to_i)) = match_machine_for_examples(spec, s, &ex.headers) {
                validate_examples_against_machine(s, ex, machine, from_i, ev_i, to_i, is_neg, lang, &mut diags);
                continue;
            }
            // Even without a matching table/machine, check any column whose header
            // matches a declared TypeDef in `spec.types`.
            if !is_neg {
                validate_examples_against_types(spec, s, ex, lang, &mut diags);
            }
        }
    }

    diags
}

#[allow(clippy::too_many_arguments)]
fn validate_examples_against_decision(
    spec: &Spec,
    sc: &Scenario,
    ex: &ExampleTable,
    d: &Decision,
    in_idxs: &[usize],
    out_idxs: &[usize],
    is_neg: bool,
    lang: Lang,
    diags: &mut Vec<Diagnostic>,
) {
    let in_domains: Vec<Domain> = d.inputs.iter().map(|c| resolve_domain(&c.ty, &spec.types)).collect();
    let out_domains: Vec<Domain> = d.outputs.iter().map(|c| resolve_domain(&c.ty, &spec.types)).collect();

    for row in &ex.rows {
        let mut parsed_ins = Vec::with_capacity(in_idxs.len());
        let mut domain_bad = false;
        for (k, &ci) in in_idxs.iter().enumerate() {
            let Some(cell) = row.cells.get(ci) else {
                domain_bad = true;
                continue;
            };
            match parse_value(cell, &in_domains[k]) {
                Ok(v) => parsed_ins.push(v),
                Err(viol) => {
                    domain_bad = true;
                    if !is_neg {
                        diags.push(domain_violation_diag(
                            row.line,
                            &d.inputs[k].label,
                            &in_domains[k],
                            viol,
                            sc.requirement.as_deref(),
                            lang,
                        ));
                    }
                }
            }
        }
        if domain_bad {
            // For a `@negative` example, an out-of-domain input is expected!
            continue;
        }
        let mut parsed_outs = Vec::with_capacity(out_idxs.len());
        let mut out_bad = false;
        for (k, &ci) in out_idxs.iter().enumerate() {
            let Some(cell) = row.cells.get(ci) else {
                out_bad = true;
                continue;
            };
            match parse_value(cell, &out_domains[k]) {
                Ok(v) => parsed_outs.push(v),
                Err(viol) => {
                    out_bad = true;
                    if !is_neg {
                        diags.push(domain_violation_diag(
                            row.line,
                            &d.outputs[k].label,
                            &out_domains[k],
                            viol,
                            sc.requirement.as_deref(),
                            lang,
                        ));
                    }
                }
            }
        }
        if out_bad {
            continue;
        }

        let input_desc = d
            .inputs
            .iter()
            .zip(parsed_ins.iter())
            .map(|(c, v)| format!("{}={}", c.label, v.display_label()))
            .collect::<Vec<_>>()
            .join(", ");

        match eval_decision(d, &parsed_ins) {
            DecisionEval::Matched { line: dline, outputs, .. } => {
                if outputs != parsed_outs {
                    if !is_neg {
                        let got = outputs.iter().map(Value::display_label).collect::<Vec<_>>().join(", ");
                        let want = parsed_outs.iter().map(Value::display_label).collect::<Vec<_>>().join(", ");
                        diags.push(
                            Diagnostic::error(
                                "RB0806",
                                row.line,
                                format!(
                                    "{} `{}` ({input_desc}): {} `{got}`, {} `{want}`",
                                    lang.t("example contradicts decision table", "例が判定表と矛盾しています:"),
                                    d.name,
                                    lang.t("table produces", "判定表の結果は"),
                                    lang.t("example expects", "例の期待値は")
                                ),
                            )
                            .req(sc.requirement.as_deref())
                            .related(dline, lang.t("matching decision table row", "一致する判定表の行"))
                            .help(lang.t(
                                "update the example row or the decision table so the spec is self-consistent",
                                "仕様全体で矛盾しないよう、例の行または判定表を修正してください",
                            )),
                        );
                    }
                } else if is_neg {
                    diags.push(
                        Diagnostic::error(
                            "RB0806",
                            row.line,
                            format!(
                                "{} `{}` ({input_desc})",
                                lang.t(
                                    "@negative example actually satisfies decision table",
                                    "@negative タグの例が判定表を満たしてしまっています:"
                                ),
                                d.name
                            ),
                        )
                        .req(sc.requirement.as_deref())
                        .related(dline, lang.t("matched decision table row", "一致した判定表の行"))
                        .help(lang.t(
                            "use an out-of-domain input for @negative examples, or remove the @negative tag",
                            "@negative の例には定義域外の入力を使うか、@negative タグを外してください",
                        )),
                    );
                }
            }
            DecisionEval::Uncovered => {
                if !is_neg {
                    diags.push(
                        Diagnostic::error(
                            "RB0806",
                            row.line,
                            format!(
                                "{} `{}` ({input_desc})",
                                lang.t("example input is not covered by decision table", "例の入力が判定表のどの行にも該当しません:"),
                                d.name
                            ),
                        )
                        .req(sc.requirement.as_deref())
                        .related(d.line, lang.t("decision table defined here", "判定表の定義")),
                    );
                }
            }
            DecisionEval::Ambiguous { .. } => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_examples_against_machine(
    sc: &Scenario,
    ex: &ExampleTable,
    m: &Machine,
    from_i: usize,
    ev_i: usize,
    to_i: usize,
    is_neg: bool,
    lang: Lang,
    diags: &mut Vec<Diagnostic>,
) {
    let state_names: Vec<String> = m.states.iter().map(|v| v.label.clone()).collect();
    let state_refs: Vec<&str> = state_names.iter().map(String::as_str).collect();
    for row in &ex.rows {
        let (Some(from_raw), Some(ev_raw), Some(to_raw)) = (row.cells.get(from_i), row.cells.get(ev_i), row.cells.get(to_i)) else {
            continue;
        };
        let from_v = resolve_state(m, from_raw);
        let to_v = resolve_state(m, to_raw);
        if from_v.is_none() {
            if !is_neg {
                diags.push(domain_violation_diag(
                    row.line,
                    &ex.headers[from_i],
                    &Domain::Enum(m.states.clone()),
                    DomainViolation::UnknownVariant {
                        raw: from_raw.clone(),
                        variants: state_names.clone(),
                        suggestion: lint::suggest(from_raw, &state_refs).map(str::to_string),
                    },
                    sc.requirement.as_deref(),
                    lang,
                ));
            }
            continue;
        }
        let from_v = from_v.unwrap();
        let matches_trans: Vec<&Transition> = m
            .transitions
            .iter()
            .filter(|t| t.from == from_v.ident && (norm(&t.event) == norm(ev_raw) || norm(&t.event_ident) == norm(ev_raw)))
            .collect();
        let valid = match to_v {
            Some(tv) => matches_trans.iter().any(|t| t.to == tv.ident),
            None => false,
        };
        if !is_neg && !valid {
            if to_v.is_none() {
                diags.push(domain_violation_diag(
                    row.line,
                    &ex.headers[to_i],
                    &Domain::Enum(m.states.clone()),
                    DomainViolation::UnknownVariant {
                        raw: to_raw.clone(),
                        variants: state_names.clone(),
                        suggestion: lint::suggest(to_raw, &state_refs).map(str::to_string),
                    },
                    sc.requirement.as_deref(),
                    lang,
                ));
            } else {
                let actual: Vec<String> = matches_trans
                    .iter()
                    .map(|t| {
                        m.states
                            .iter()
                            .find(|s| s.ident == t.to)
                            .map(|s| s.label.clone())
                            .unwrap_or_else(|| t.to.clone())
                    })
                    .collect();
                let detail = if actual.is_empty() {
                    lang.t("no such transition is allowed", "その遷移は許可されていません").to_string()
                } else {
                    format!("{} `{}`", lang.t("machine transitions to", "状態遷移の遷移先は"), actual.join(" / "))
                };
                diags.push(
                    Diagnostic::error(
                        "RB0806",
                        row.line,
                        format!(
                            "{} `{}` (`{from_raw}` --`{ev_raw}`--> `{to_raw}`): {detail}",
                            lang.t("example contradicts state machine", "例が状態遷移と矛盾しています:"),
                            m.name
                        ),
                    )
                    .req(sc.requirement.as_deref())
                    .related(m.line, lang.t("state machine defined here", "状態遷移の定義")),
                );
            }
        } else if is_neg && valid {
            diags.push(
                Diagnostic::error(
                    "RB0806",
                    row.line,
                    format!(
                        "{} `{}` (`{from_raw}` --`{ev_raw}`--> `{to_raw}`)",
                        lang.t(
                            "@negative example is actually a valid transition in",
                            "@negative タグの例が実際には有効な遷移です:"
                        ),
                        m.name
                    ),
                )
                .req(sc.requirement.as_deref())
                .related(m.line, lang.t("state machine defined here", "状態遷移の定義")),
            );
        }
    }
}

fn validate_examples_against_types(spec: &Spec, sc: &Scenario, ex: &ExampleTable, lang: Lang, diags: &mut Vec<Diagnostic>) {
    for (ci, header) in ex.headers.iter().enumerate() {
        let hn = norm(header);
        let Some(td) = spec
            .types
            .iter()
            .find(|t| t.origin == Origin::Declared && (norm(&t.name) == hn || norm(&t.ident) == hn))
        else {
            continue;
        };
        let domain = match &td.kind {
            TypeKind::Enum { variants } => Domain::Enum(variants.clone()),
            TypeKind::Int { min, max } => Domain::Int { min: *min, max: *max },
            TypeKind::Bool => Domain::Bool,
        };
        for row in &ex.rows {
            if let Some(cell) = row.cells.get(ci) {
                if let Err(viol) = parse_value(cell, &domain) {
                    diags.push(domain_violation_diag(row.line, header, &domain, viol, sc.requirement.as_deref(), lang));
                }
            }
        }
    }
}

fn domain_violation_diag(line: usize, col_label: &str, domain: &Domain, viol: DomainViolation, req: Option<&str>, lang: Lang) -> Diagnostic {
    match viol {
        DomainViolation::UnknownVariant { raw, variants, suggestion } => {
            let mut d = Diagnostic::error(
                "RB0807",
                line,
                format!(
                    "{} `{col_label}`: `{raw}` ({})",
                    lang.t("example value is outside declared domain for", "例の値が宣言された定義域の外にあります:"),
                    variants.join(", ")
                ),
            )
            .req(req);
            if let Some(sug) = suggestion {
                d = d.help(format!("{} `{sug}`?", lang.t("did you mean", "もしかして")));
            } else {
                d = d.help(lang.t(
                    "use a declared value, or tag this scenario/Examples block with `@negative`",
                    "宣言された値を使うか、異常系テストなら `@negative` タグを付けてください",
                ));
            }
            d
        }
        DomainViolation::OutOfRange { raw, value: _, min, max } => {
            let range = match (min, max) {
                (Some(a), Some(b)) => format!("{a}..={b}"),
                (Some(a), None) => format!(">= {a}"),
                (None, Some(b)) => format!("<= {b}"),
                (None, None) => "Int".to_string(),
            };
            Diagnostic::error(
                "RB0807",
                line,
                format!(
                    "{} `{col_label}`: `{raw}` ({range})",
                    lang.t("example value is out of declared range for", "例の値が宣言された範囲外です:")
                ),
            )
            .req(req)
            .help(lang.t(
                "use a value inside the range, or tag this scenario/Examples block with `@negative`",
                "範囲内の値を使うか、異常系テストなら `@negative` タグを付けてください",
            ))
        }
        DomainViolation::TypeMismatch { raw, expected } => Diagnostic::error(
            "RB0807",
            line,
            format!(
                "{} `{col_label}`: `{raw}` ({} {expected}, {})",
                lang.t("example value has wrong type for", "例の値の型が一致しません:"),
                lang.t("expected", "期待:"),
                domain.describe()
            ),
        )
        .req(req)
        .help(lang.t(
            "match the declared column type, or tag this scenario/Examples block with `@negative`",
            "宣言された列の型に合わせるか、異常系テストなら `@negative` タグを付けてください",
        )),
    }
}
