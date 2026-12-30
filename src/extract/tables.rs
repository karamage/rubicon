//! Typing tables: declared types, decision tables and state machines.

use regex::Regex;
use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

use super::cells::{self, RawPat};
use super::{RawMermaid, RawTable, RawType, SectionDecl};
use crate::diag::{Diagnostic, Lang};
use crate::ident::{self, Idents};
use crate::ir::*;
use crate::markdown::{Inlines, Row};
use crate::text::{self, nfkc};

const ARROWS: &[&str] = &["→", "->", "=>", "⇒", "⟶", "➡"];

fn norm(s: &str) -> String {
    nfkc(s).trim().to_lowercase().chars().filter(|c| !c.is_whitespace()).collect()
}

/// Index of an arrow-only header cell.
pub fn arrow_column(h: &Row) -> Option<usize> {
    h.cells.iter().position(|c| ARROWS.contains(&c.plain().trim()))
}

/// Whether the header marks outputs with an arrow (`| → |` or `| → fee |`).
pub fn has_arrow(h: &Row) -> bool {
    arrow_column(h).is_some() || arrow_prefixed(h).is_some()
}

fn arrow_prefixed(h: &Row) -> Option<usize> {
    h.cells.iter().position(|c| {
        let t = c.plain();
        let t = t.trim();
        ARROWS.iter().any(|a| t.starts_with(a) && t.len() > a.len())
    })
}

fn is_transition_caption(c: &str) -> bool {
    let l = c.to_lowercase();
    ["状態遷移", "state transition", "state machine", "lifecycle"].iter().any(|k| l.contains(k))
}

pub fn is_decision_caption(c: &str) -> bool {
    let l = c.to_lowercase();
    [
        "判定表",
        "決定表",
        "デシジョンテーブル",
        "decision table",
        "decision:",
        "決定テーブル",
        "判定テーブル",
    ]
    .iter()
    .any(|k| l.contains(k))
}

const FROM: &[&str] = &[
    "現在の状態",
    "現状態",
    "遷移元",
    "遷移前",
    "遷移前の状態",
    "元の状態",
    "状態",
    "from",
    "source",
    "current",
    "currentstate",
    "state",
    "fromstate",
    "sourcestate",
];
const EVENT: &[&str] = &[
    "イベント",
    "操作",
    "トリガー",
    "トリガ",
    "契機",
    "アクション",
    "事象",
    "event",
    "trigger",
    "action",
    "command",
    "on",
    "input",
];
const TO: &[&str] = &[
    "次の状態",
    "遷移先",
    "遷移後",
    "遷移後の状態",
    "次状態",
    "新しい状態",
    "to",
    "target",
    "next",
    "nextstate",
    "tostate",
    "newstate",
    "targetstate",
];
const GUARD: &[&str] = &["条件", "ガード", "ガード条件", "guard", "condition", "if", "when"];

fn header_role(cell: &Inlines, words: &[&str]) -> bool {
    let (label, _) = ident::split_alias(&cell.plain());
    let n = norm(&label);
    words.iter().any(|w| norm(w) == n)
}

fn transition_columns(h: &Row) -> Option<(usize, Option<usize>, usize, Option<usize>)> {
    let find = |w: &[&str]| h.cells.iter().position(|c| header_role(c, w));
    let to = find(TO)?;
    let from = h.cells.iter().enumerate().position(|(i, c)| i != to && header_role(c, FROM))?;
    let event = h.cells.iter().enumerate().position(|(i, c)| i != to && i != from && header_role(c, EVENT));
    let guard = h
        .cells
        .iter()
        .enumerate()
        .position(|(i, c)| i != to && i != from && Some(i) != event && header_role(c, GUARD));
    Some((from, event, to, guard))
}

pub fn is_transition_header(h: &Row) -> bool {
    transition_columns(h).is_some()
}

fn find_type(types: &[TypeDef], name: &str) -> Option<usize> {
    let n = norm(name);
    if n.is_empty() {
        return None;
    }
    types.iter().position(|t| norm(&t.name) == n || norm(&t.ident) == n)
}

fn find_variant<'v>(vs: &'v [Variant], label: &str, alias: Option<&str>) -> Option<&'v Variant> {
    let n = norm(label);
    vs.iter()
        .find(|v| norm(&v.label) == n || norm(&v.ident) == n)
        .or_else(|| alias.and_then(|a| vs.iter().find(|v| v.ident == a || norm(&v.label) == norm(a))))
}

/// Parse a types-section value list into a type kind.
fn type_kind(values: &str, owner: &str, ids: &mut Idents) -> TypeKind {
    let v = values.trim().trim_matches('`');
    let l = v.to_lowercase();
    let stripped = l
        .trim_end_matches("の整数値")
        .trim_end_matches("の整数")
        .trim_end_matches("(整数)")
        .trim_end_matches(" integer")
        .trim_end_matches(" int")
        .trim();
    if matches!(
        l.as_str(),
        "bool" | "boolean" | "真偽値" | "真偽" | "ブール" | "ブール値" | "true / false" | "true/false" | "true | false"
    ) {
        return TypeKind::Bool;
    }
    if matches!(stripped, "int" | "integer" | "整数" | "整数値") {
        return TypeKind::Int { min: None, max: None };
    }
    let mut unit = None;
    if let Some(p) = cells::parse_numeric(stripped, &mut unit) {
        match p {
            RawPat::Range(a, b) => return TypeKind::Int { min: a, max: b },
            RawPat::Int(n) => return TypeKind::Int { min: Some(n), max: Some(n) },
            _ => {}
        }
    }
    let mut variants = Vec::new();
    let mut parts = vec![v.to_string()];
    for sep in ["|", ",", "、", "，", "／", " / ", " or "] {
        parts = parts.iter().flat_map(|p| p.split(sep).map(str::to_string).collect::<Vec<_>>()).collect();
    }
    for (i, p) in parts.iter().enumerate() {
        let p = p.trim().trim_matches(['`', '*']).trim();
        if p.is_empty() {
            continue;
        }
        let (label, alias) = ident::split_alias(p);
        if variants.iter().any(|x: &Variant| x.label == label) {
            continue;
        }
        let id = ids.variant_ident(&label, alias.as_deref(), owner, i);
        variants.push(Variant { label, ident: id });
    }
    TypeKind::Enum { variants }
}

pub fn build_types(raw: &[RawType], ids: &mut Idents, lang: Lang, diags: &mut Vec<Diagnostic>) -> Vec<TypeDef> {
    let mut out: Vec<TypeDef> = Vec::new();
    for (n, r) in raw.iter().enumerate() {
        if let Some(prev) = out.iter().find(|t| norm(&t.name) == norm(&r.label)) {
            diags.push(
                Diagnostic::warning(
                    "RB0401",
                    r.line,
                    format!("{} `{}`", lang.t("type defined twice:", "型が二重に定義されています:"), r.label),
                )
                .related(prev.line, lang.t("first defined here", "最初の定義")),
            );
            continue;
        }
        let ident = ids.type_ident(&r.label, r.alias.as_deref(), &format!("Type{}", n + 1));
        let kind = type_kind(&r.values, &ident, ids);
        out.push(TypeDef {
            name: r.label.clone(),
            ident,
            kind,
            line: r.line,
            origin: Origin::Declared,
        });
    }
    out
}

fn single_code(c: &Inlines) -> Option<String> {
    let non_empty: Vec<_> = c.spans.iter().filter(|s| !s.text.trim().is_empty()).collect();
    if non_empty.len() == 1 && non_empty[0].code {
        Some(non_empty[0].text.clone())
    } else {
        None
    }
}

fn clean_caption(c: &str) -> String {
    let mut s = c.trim().trim_end_matches([':', '：']).trim().to_string();
    for p in [
        "判定表",
        "決定表",
        "デシジョンテーブル",
        "決定テーブル",
        "判定テーブル",
        "Decision table",
        "decision table",
        "Decision",
        "decision",
        "状態遷移表",
        "状態遷移",
        "State transitions",
        "State transition table",
        "state transitions",
        "Rule",
        "rule",
        "ルール",
    ] {
        if let Some(r) = s.strip_prefix(p) {
            s = r.trim_start_matches([':', '：', ' ', '-', '—']).trim().to_string();
        }
    }
    let s = s.trim_end_matches(['。', '.']);
    // Headings lend their names: drop section numbers (`5.`, `3.2`, `第3章`) and
    // a leading requirement id (`FR-004 会員ランク`).
    static NUM: OnceLock<Regex> = OnceLock::new();
    let num = NUM.get_or_init(|| Regex::new(r"^(?:第?\d+(?:\.\d+)*[.章節)]?\s+|[A-Z][A-Z0-9]*(?:-[A-Z0-9]+)*-\d+[A-Za-z]?\s+)").unwrap());
    let s = num.replace(s, "");
    let s = s.trim();
    if s.is_empty() {
        c.trim().to_string()
    } else {
        s.to_string()
    }
}

/// Name and identifier candidate from a caption: `手数料 (fee)`, `` `fee` ``.
fn name_from(caption: &str) -> (String, Option<String>) {
    // A caption paragraph may carry clause lines too (`Policy: first match`).
    let line = caption
        .lines()
        .find(|l| is_decision_caption(l) || is_transition_caption(l))
        .or_else(|| caption.lines().find(|l| super::clauses::parse_clause(l).is_none()))
        .unwrap_or(caption);
    let c = clean_caption(line);
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| Regex::new(r"`([A-Za-z_][A-Za-z0-9_]*)`").unwrap());
    if let Some(m) = re.captures(&c) {
        let id = m.get(1).unwrap().as_str().to_string();
        let label = re.replace(&c, "").trim().to_string();
        return (if label.is_empty() { id.clone() } else { label }, Some(id));
    }
    // A requirement id in parentheses is not a name.
    let (label, alias) = ident::split_alias(&c);
    let alias = alias.filter(|a| !super::ref_re().is_match(a));
    (label, alias)
}

struct ColumnSpec {
    label: String,
    alias: Option<String>,
    annotation: Option<String>,
}

fn column_spec(h: &Inlines) -> ColumnSpec {
    let raw = h.plain();
    let mut raw = raw.trim();
    for a in ARROWS {
        raw = raw.trim_start_matches(a).trim();
    }
    let annotation = ident::annotation_type(raw);
    let (label, alias) = ident::split_alias(raw);
    // `weight (g)`, `timeout (ms)`: a unit, not an identifier.
    let alias = alias.filter(|a| !is_unit(a));
    // `金額 (0..=10000)` — a domain written in parentheses.
    let annotation = annotation.or_else(|| {
        let s = raw.trim();
        for (o, c) in [('(', ')'), ('（', '）')] {
            if s.ends_with(c) {
                if let Some(p) = s.rfind(o) {
                    let inner = &s[p + o.len_utf8()..s.len() - c.len_utf8()];
                    let mut u = None;
                    if cells::parse_numeric(inner, &mut u).is_some() {
                        return Some(inner.trim().to_string());
                    }
                }
            }
        }
        None
    });
    let label = if annotation.is_some() && alias.is_none() {
        // Strip the `(…)` annotation from the label.
        match label.rfind(['(', '（']) {
            Some(p) => label[..p].trim().to_string(),
            None => label,
        }
    } else {
        label
    };
    ColumnSpec { label, alias, annotation }
}

fn is_unit(a: &str) -> bool {
    let (fam, _) = super::constraint::unit_family(a);
    let known = !fam.is_empty() && fam != a.trim().to_lowercase();
    known
        || matches!(
            a.trim().to_lowercase().as_str(),
            "g" | "kg" | "mg" | "t" | "m" | "cm" | "mm" | "km" | "usd" | "eur" | "px" | "pt" | "bps" | "%"
        )
}

fn nonnegative(p: &RawPat) -> bool {
    match p {
        RawPat::Int(n) => *n >= 0,
        RawPat::Range(Some(a), _) => *a >= 0,
        RawPat::Range(None, _) => false,
        RawPat::Alt(v) => v.iter().all(nonnegative),
        _ => true,
    }
}

fn int_type_expr(min: Option<i64>, max: Option<i64>) -> String {
    match (min, max) {
        (Some(a), Some(b)) => format!("Int where self >= {a} and self <= {b}"),
        (Some(a), None) => format!("Int where self >= {a}"),
        (None, Some(b)) => format!("Int where self <= {b}"),
        (None, None) => "Int".to_string(),
    }
}

fn to_pattern(p: &RawPat, variants: Option<&[Variant]>) -> Result<Pattern, String> {
    Ok(match p {
        RawPat::Any => Pattern::Any,
        RawPat::Int(n) => Pattern::Int { value: *n },
        RawPat::Bool(b) => Pattern::Bool { value: *b },
        RawPat::Range(a, b) => Pattern::Range { min: *a, max: *b },
        RawPat::Str(s) => Pattern::Str { value: s.clone() },
        RawPat::Expr(e) => Pattern::Expr { source: e.clone() },
        RawPat::Decimal(d) => return Err(d.clone()),
        RawPat::Label(l, a) => {
            let vs = variants.unwrap_or(&[]);
            match find_variant(vs, l, a.as_deref()) {
                Some(v) => Pattern::Enum {
                    label: v.label.clone(),
                    ident: v.ident.clone(),
                },
                None => return Err(l.clone()),
            }
        }
        RawPat::Alt(v) => Pattern::Alt {
            of: v.iter().map(|x| to_pattern(x, variants)).collect::<Result<_, _>>()?,
        },
    })
}

#[derive(PartialEq)]
enum ColKind {
    Int,
    Bool,
    Enum,
    Str,
    Expr,
    Empty,
    Mixed,
}

fn col_kind(pats: &[RawPat]) -> ColKind {
    let vals: Vec<&RawPat> = pats.iter().filter(|p| **p != RawPat::Any).collect();
    if vals.is_empty() {
        return ColKind::Empty;
    }
    if vals.iter().all(|p| matches!(p, RawPat::Expr(_))) {
        return ColKind::Expr;
    }
    let non_expr: Vec<&&RawPat> = vals.iter().filter(|p| !matches!(p, RawPat::Expr(_))).collect();
    if non_expr.iter().all(|p| p.is_numeric()) {
        ColKind::Int
    } else if non_expr.iter().all(|p| p.is_bool()) {
        ColKind::Bool
    } else if non_expr.iter().all(|p| p.is_label()) {
        ColKind::Enum
    } else if non_expr.iter().all(|p| matches!(p, RawPat::Str(_))) {
        ColKind::Str
    } else {
        ColKind::Mixed
    }
}

/// Type an enum column: annotation, a declared type of that name, a declared
/// enum containing every label, or a new enum inferred from the table.
#[allow(clippy::too_many_arguments)]
fn enum_column(
    spec: &ColumnSpec,
    pats: &[RawPat],
    types: &mut Vec<TypeDef>,
    ids: &mut Idents,
    owner: &str,
    line: usize,
    inferred: &mut Vec<String>,
) -> Result<(String, Vec<Variant>), String> {
    let labels: Vec<(String, Option<String>)> = pats.iter().flat_map(RawPat::labels).collect();
    let pick = spec
        .annotation
        .as_deref()
        .and_then(|a| find_type(types, a))
        .or_else(|| find_type(types, &spec.label))
        .or_else(|| spec.alias.as_deref().and_then(|a| find_type(types, a)))
        .filter(|&i| matches!(types[i].kind, TypeKind::Enum { .. }))
        .or_else(|| {
            let cands: Vec<usize> = types
                .iter()
                .enumerate()
                .filter(|(_, t)| match &t.kind {
                    TypeKind::Enum { variants } => labels.iter().all(|(l, a)| find_variant(variants, l, a.as_deref()).is_some()),
                    _ => false,
                })
                .map(|(i, _)| i)
                .collect();
            (cands.len() == 1).then(|| cands[0])
        });
    if let Some(i) = pick {
        if let TypeKind::Enum { variants } = &types[i].kind {
            return Ok((types[i].ident.clone(), variants.clone()));
        }
    }
    if let Some(a) = &spec.annotation {
        return Err(a.clone());
    }
    let tname = ids.type_ident(
        &spec.label,
        spec.alias.as_deref(),
        &format!("{}{}", text::pascal_case(owner).unwrap_or_else(|| "D".into()), "Value"),
    );
    let mut variants: Vec<Variant> = Vec::new();
    for (l, a) in labels {
        if find_variant(&variants, &l, a.as_deref()).is_none() {
            let i = variants.len();
            let id = ids.variant_ident(&l, a.as_deref(), &tname, i);
            variants.push(Variant { label: l, ident: id });
        }
    }
    types.push(TypeDef {
        name: spec.label.clone(),
        ident: tname.clone(),
        kind: TypeKind::Enum { variants: variants.clone() },
        line,
        origin: Origin::Inferred,
    });
    inferred.push(spec.label.clone());
    Ok((tname, variants))
}

#[allow(clippy::too_many_arguments)]
pub fn build_decision(
    rt: &RawTable,
    decls: &BTreeMap<usize, SectionDecl>,
    constraints: &[Constraint],
    ids: &mut Idents,
    types: &mut Vec<TypeDef>,
    taken: &mut HashSet<String>,
    lang: Lang,
    diags: &mut Vec<Diagnostic>,
) -> Option<Decision> {
    let t = &rt.table;
    let ncols = t.header.cells.len();
    let (inputs_idx, outputs_idx): (Vec<usize>, Vec<usize>) = if let Some(a) = arrow_column(&t.header) {
        ((0..a).collect(), (a + 1..ncols).collect())
    } else if let Some(a) = arrow_prefixed(&t.header) {
        ((0..a).collect(), (a..ncols).collect())
    } else {
        ((0..ncols.saturating_sub(1)).collect(), vec![ncols.saturating_sub(1)])
    };
    if inputs_idx.is_empty() || outputs_idx.is_empty() {
        diags.push(
            Diagnostic::error(
                "RB0505",
                t.line,
                lang.t(
                    "decision table needs at least one input and one output column",
                    "判定表には入力列と出力列が1つ以上必要です",
                ),
            )
            .req(rt.req.as_deref()),
        );
        return None;
    }
    let (label, alias) = name_from(rt.caption.as_deref().or(rt.heading.as_deref()).unwrap_or("decision"));
    let fallback = rt
        .req
        .as_deref()
        .and_then(text::snake_case)
        .unwrap_or_else(|| format!("decision{}", taken.len() + 1));
    let ident = ident::local_ident(&label, alias.as_deref(), &fallback, taken);

    let specs: Vec<ColumnSpec> = t.header.cells.iter().map(column_spec).collect();
    let mut units: Vec<Option<String>> = vec![None; ncols];
    let mut unit_conflict: Vec<Option<(String, usize)>> = vec![None; ncols];
    let mut raw_rows: Vec<(usize, Vec<RawPat>)> = Vec::new();
    for row in &t.rows {
        let mut pats = Vec::new();
        for c in 0..ncols {
            let cell = row.cells.get(c).cloned().unwrap_or_default();
            let mut u = None;
            let p = cells::parse_cell(&cell.plain(), single_code(&cell).as_deref(), &mut u);
            if let Some(u) = u {
                match &units[c] {
                    None => units[c] = Some(u),
                    Some(prev) if *prev != u && unit_conflict[c].is_none() => unit_conflict[c] = Some((u, row.line)),
                    _ => {}
                }
            }
            pats.push(p);
        }
        raw_rows.push((row.line, pats));
    }
    for (c, conflict) in unit_conflict.iter().enumerate() {
        if let Some((u, line)) = conflict {
            diags.push(
                Diagnostic::warning(
                    "RB0509",
                    *line,
                    format!(
                        "{} `{}`: `{}` / `{}`",
                        lang.t("units disagree in column", "列内で単位が一致しません"),
                        specs[c].label,
                        units[c].clone().unwrap_or_default(),
                        u
                    ),
                )
                .req(rt.req.as_deref())
                .help(lang.t("use one unit per column", "1つの列では1つの単位に揃えてください")),
            );
        }
    }

    let mut ok = true;
    let mut inferred: Vec<String> = Vec::new();
    let mut undeclared_int: Vec<String> = Vec::new();
    let mut columns: Vec<(Column, Option<Vec<Variant>>)> = Vec::new();
    let mut local = HashSet::new();
    for &c in inputs_idx.iter().chain(outputs_idx.iter()) {
        let is_out = outputs_idx.contains(&c);
        let spec = &specs[c];
        let pats: Vec<RawPat> = raw_rows.iter().map(|(_, p)| p[c].clone()).collect();
        let kind = col_kind(&pats);
        let kind = if kind == ColKind::Empty && !is_out { ColKind::Int } else { kind };
        let (ty, variants) = match kind {
            ColKind::Int => {
                let declared = spec
                    .annotation
                    .as_deref()
                    .and_then(|a| find_type(types, a))
                    .or_else(|| find_type(types, &spec.label))
                    .or_else(|| spec.alias.as_deref().and_then(|a| find_type(types, a)));
                if let Some(i) = declared.filter(|&i| matches!(types[i].kind, TypeKind::Int { .. })) {
                    (types[i].ident.clone(), None)
                } else if let Some(a) = spec.annotation.as_deref().filter(|a| {
                    let mut u = None;
                    cells::parse_numeric(a, &mut u).is_some()
                }) {
                    let mut u = None;
                    match cells::parse_numeric(a, &mut u) {
                        Some(RawPat::Range(lo, hi)) => (int_type_expr(lo, hi), None),
                        Some(RawPat::Int(n)) => (int_type_expr(Some(n), Some(n)), None),
                        _ => ("Int".to_string(), None),
                    }
                } else if !is_out {
                    // Domain from a numeric constraint on the same subject.
                    let key = norm(&spec.label);
                    let from_constraints = constraints
                        .iter()
                        .filter(|k| norm(&k.subject) == key || spec.alias.as_deref().is_some_and(|a| norm(&k.subject) == norm(a)));
                    let mut lo: Option<i64> = None;
                    let mut hi: Option<i64> = None;
                    let mut found = false;
                    for k in from_constraints {
                        found = true;
                        if let Some(b) = &k.lower {
                            let v = if b.inclusive { b.value.ceil() as i64 } else { b.value.floor() as i64 + 1 };
                            lo = Some(lo.map_or(v, |x: i64| x.max(v)));
                        }
                        if let Some(b) = &k.upper {
                            let v = if b.inclusive { b.value.floor() as i64 } else { b.value.ceil() as i64 - 1 };
                            hi = Some(hi.map_or(v, |x: i64| x.min(v)));
                        }
                    }
                    if !found {
                        // Counts, amounts and durations are non-negative: when no row
                        // mentions a negative value, check 0.. and say so.
                        let numeric = pats.iter().any(|p| !matches!(p, RawPat::Any));
                        if numeric && pats.iter().all(nonnegative) {
                            lo = Some(0);
                            undeclared_int.push(format!("{} (≥ 0)", spec.label));
                        } else {
                            undeclared_int.push(spec.label.clone());
                        }
                    }
                    (int_type_expr(lo, hi), None)
                } else {
                    ("Int".to_string(), None)
                }
            }
            ColKind::Bool => ("Bool".to_string(), None),
            ColKind::Str => ("Str".to_string(), None),
            ColKind::Enum => match enum_column(spec, &pats, types, ids, &label, t.line, &mut inferred) {
                Ok((ty, vs)) => (ty, Some(vs)),
                Err(a) => {
                    diags.push(
                        Diagnostic::error(
                            "RB0506",
                            t.header.line,
                            format!("{} `{}`: `{a}`", lang.t("unknown column type in", "列の型が見つかりません"), spec.label),
                        )
                        .req(rt.req.as_deref()),
                    );
                    ok = false;
                    ("Int".to_string(), None)
                }
            },
            ColKind::Expr => (
                spec.annotation
                    .as_deref()
                    .and_then(|a| find_type(types, a).map(|i| types[i].ident.clone()))
                    .unwrap_or_else(|| "Int".to_string()),
                None,
            ),
            ColKind::Empty => {
                diags.push(
                    Diagnostic::error(
                        "RB0505",
                        t.header.line,
                        format!("{} `{}`", lang.t("output column has no values:", "出力列に値がありません:"), spec.label),
                    )
                    .req(rt.req.as_deref()),
                );
                ok = false;
                ("Int".to_string(), None)
            }
            ColKind::Mixed => {
                let sample: Vec<String> = t.rows.iter().filter_map(|r| r.cells.get(c).map(|x| x.plain())).take(4).collect();
                diags.push(
                    Diagnostic::error(
                        "RB0506",
                        t.header.line,
                        format!(
                            "{} `{}` ({})",
                            lang.t("column mixes numbers, labels and booleans:", "列に数値・ラベル・真偽値が混在しています:"),
                            spec.label,
                            sample.join(", ")
                        ),
                    )
                    .req(rt.req.as_deref())
                    .help(lang.t(
                        "one column holds one kind of value; split it or declare its type",
                        "1つの列には1種類の値だけを書いてください。列を分けるか型を宣言してください",
                    )),
                );
                ok = false;
                ("Int".to_string(), None)
            }
        };
        let ascii = spec.alias.is_some() || spec.label.is_ascii();
        let col_ident = if ascii {
            ident::local_ident(
                &spec.label,
                spec.alias.as_deref(),
                &format!("{}{}", if is_out { "out" } else { "in" }, c + 1),
                &mut local,
            )
        } else if is_out && outputs_idx.len() == 1 {
            ident.clone()
        } else {
            // Name a Japanese column after its declared type (`プラン` → `plan`).
            let from_type = (ty.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') && !matches!(ty.as_str(), "Int" | "Bool" | "Str"))
                .then(|| text::snake_case(&ty))
                .flatten();
            ident::local_ident("", from_type.as_deref(), &format!("{}{}", if is_out { "out" } else { "in" }, c + 1), &mut local)
        };
        columns.push((
            Column {
                label: spec.label.clone(),
                ident: col_ident,
                ty,
                unit: units[c].clone(),
            },
            variants,
        ));
    }

    let n_in = inputs_idx.len();
    let all_idx: Vec<usize> = inputs_idx.iter().chain(outputs_idx.iter()).copied().collect();
    let mut rows = Vec::new();
    for (line, pats) in &raw_rows {
        let mut ins = Vec::new();
        let mut outs = Vec::new();
        for (k, &c) in all_idx.iter().enumerate() {
            let (col, vs) = &columns[k];
            let raw = t
                .rows
                .iter()
                .find(|r| r.line == *line)
                .and_then(|r| r.cells.get(c))
                .map(|x| x.display())
                .unwrap_or_default();
            let p = &pats[c];
            let is_out = k >= n_in;
            if is_out && matches!(p, RawPat::Any | RawPat::Range(..) | RawPat::Alt(_)) {
                diags.push(
                    Diagnostic::error(
                        "RB0505",
                        *line,
                        format!(
                            "{} `{}`: `{}`",
                            lang.t("output must be a single value in column", "出力は単一の値でなければなりません。列"),
                            col.label,
                            raw.trim()
                        ),
                    )
                    .req(rt.req.as_deref()),
                );
                ok = false;
                continue;
            }
            if !is_out && matches!(p, RawPat::Expr(_)) {
                diags.push(
                    Diagnostic::error(
                        "RB0505",
                        *line,
                        format!(
                            "{} `{}`",
                            lang.t("an input cell cannot be an expression:", "入力セルに式は書けません:"),
                            raw.trim()
                        ),
                    )
                    .req(rt.req.as_deref()),
                );
                ok = false;
                continue;
            }
            match to_pattern(p, vs.as_deref()) {
                Ok(pat) => {
                    let cell = Cell {
                        raw: raw.trim().to_string(),
                        pattern: pat,
                    };
                    if is_out {
                        outs.push(cell)
                    } else {
                        ins.push(cell)
                    }
                }
                Err(bad) => {
                    let msg = if matches!(p, RawPat::Decimal(_)) || matches!(p, RawPat::Alt(v) if v.iter().any(|x| matches!(x, RawPat::Decimal(_)))) {
                        format!(
                            "{} `{bad}`",
                            lang.t(
                                "decimal numbers cannot be decided exactly; use integer units (cents, basis points):",
                                "小数は厳密に判定できません。整数の単位（銭・ベーシスポイント等）で書いてください:"
                            )
                        )
                    } else {
                        let cands: Vec<&str> = vs.as_deref().unwrap_or(&[]).iter().map(|v| v.label.as_str()).collect();
                        let mut m = format!(
                            "`{bad}` {} `{}` ({})",
                            lang.t("is not a value of", "は次の型の値ではありません:"),
                            col.ty,
                            cands.join(", ")
                        );
                        if let Some(s) = crate::lint::suggest(&bad, &cands) {
                            m.push_str(&format!(" — {} `{s}`?", lang.t("did you mean", "もしかして")));
                        }
                        m
                    };
                    diags.push(Diagnostic::error("RB0505", *line, msg).req(rt.req.as_deref()));
                    ok = false;
                }
            }
        }
        rows.push(DecisionRow {
            line: *line,
            inputs: ins,
            outputs: outs,
        });
    }

    if !inferred.is_empty() {
        diags.push(
            Diagnostic::note(
                "RB0507",
                t.header.line,
                format!(
                    "{} {}",
                    lang.t("column type inferred from this table only:", "列の型をこの表の値だけから推定しました:"),
                    inferred.join(", ")
                ),
            )
            .req(rt.req.as_deref())
            .help(lang.t(
                "declare the type in a `## Types` section so a value missing from every row is reported",
                "`## 型` セクションで型を宣言すると、どの行にも書かれていない値の漏れも検出できます",
            )),
        );
    }
    if !undeclared_int.is_empty() {
        diags.push(
            Diagnostic::note(
                "RB0507",
                t.header.line,
                format!(
                    "{} {}",
                    lang.t(
                        "numeric domain not declared; checking all integers (or ≥ 0 when no row is negative) for:",
                        "数値の定義域が宣言されていないため、全整数（負の値を使う行がなければ 0 以上）で検査します:"
                    ),
                    undeclared_int.join(", ")
                ),
            )
            .req(rt.req.as_deref())
            .help(lang.t(
                "write the domain in the header (`amount (0..=10000)`) or state it in prose (`金額は0円以上とする`)",
                "ヘッダに定義域を書く（`金額 (0..=10000)`）か、本文で範囲を述べてください（例: `金額は0円以上とする`）",
            )),
        );
    }

    let first_match = rt.section.and_then(|s| decls.get(&s)).is_some_and(|d| d.first_match)
        || rt.caption.as_deref().is_some_and(|c| {
            let l = c.to_lowercase();
            l.contains("first match") || l.contains("first_match") || l.contains("上から") || l.contains("先勝ち")
        });
    let (inputs, outputs): (Vec<Column>, Vec<Column>) = {
        let cols: Vec<Column> = columns.into_iter().map(|(c, _)| c).collect();
        let (a, b) = cols.split_at(n_in);
        (a.to_vec(), b.to_vec())
    };
    Some(Decision {
        name: label,
        ident,
        line: t.line,
        requirement: rt.req.clone(),
        section: rt.section,
        inputs,
        outputs,
        rows,
        policy: if first_match { "first_match" } else { "disjoint" }.to_string(),
        verdict: if ok {
            None
        } else {
            Some(Verdict {
                status: VerdictStatus::Skipped,
                detail: Some("the table has cell errors".to_string()),
            })
        },
        nested: rt.nested,
    })
}

struct MachineBuilder {
    states: Vec<(String, Option<String>)>,
    rows: Vec<(String, String, Option<String>, String, Option<String>, usize)>,
    initial: Option<(String, usize)>,
    terminal: Vec<(String, usize)>,
}

impl MachineBuilder {
    fn state(&mut self, label: &str, alias: Option<String>) {
        let n = norm(label);
        if !self.states.iter().any(|(l, _)| norm(l) == n) {
            self.states.push((label.to_string(), alias));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn finish_machine(
    b: MachineBuilder,
    name_src: &str,
    line: usize,
    section: Option<usize>,
    req: Option<String>,
    source: &str,
    nested: bool,
    decls: &BTreeMap<usize, SectionDecl>,
    ids: &mut Idents,
    types: &mut Vec<TypeDef>,
    taken: &mut HashSet<String>,
    lang: Lang,
    diags: &mut Vec<Diagnostic>,
) -> Option<Machine> {
    let mut b = b;
    if b.rows.is_empty() {
        return None;
    }
    let (label, alias) = name_from(name_src);
    let n = taken.iter().filter(|t| t.starts_with(|c: char| c.is_ascii_uppercase())).count() + 1;
    let fallback = req.as_deref().and_then(text::pascal_case).unwrap_or_else(|| format!("Machine{n}"));
    let ident = ids.type_ident(&label, alias.as_deref(), &fallback);
    taken.insert(ident.clone());
    let state_type = ids.fresh(&format!("{ident}State"));
    let decl = section.and_then(|s| decls.get(&s)).cloned().unwrap_or_default();
    if b.initial.is_none() {
        b.initial = decl.initial.clone();
    }
    b.terminal.extend(decl.terminal.clone());
    // States named only in initial/terminal declarations are still states,
    // but an unknown name is more likely a typo: report it.
    let mut variants: Vec<Variant> = Vec::new();
    for (i, (l, a)) in b.states.iter().enumerate() {
        let id = ids.variant_ident(l, a.as_deref(), &state_type, i);
        variants.push(Variant { label: l.clone(), ident: id });
    }
    let resolve = |s: &str, vs: &[Variant]| -> Option<String> {
        let (l, a) = ident::split_alias(s);
        find_variant(vs, &l, a.as_deref()).map(|v| v.ident.clone())
    };
    let mut initial_assumed = false;
    let (initial, initial_line) = match &b.initial {
        Some((s, l)) => match resolve(s, &variants) {
            Some(id) => (Some(id), Some(*l)),
            None => {
                diags.push(
                    Diagnostic::error(
                        "RB0604",
                        *l,
                        format!(
                            "{} `{s}`",
                            lang.t("initial state is not a state of the machine:", "初期状態が状態の一覧にありません:"),
                        ),
                    )
                    .req(req.as_deref())
                    .note_line(format!(
                        "{}: {}",
                        lang.t("states", "状態"),
                        variants.iter().map(|v| v.label.as_str()).collect::<Vec<_>>().join(", ")
                    )),
                );
                (None, Some(*l))
            }
        },
        None => {
            initial_assumed = true;
            diags.push(
                Diagnostic::warning(
                    "RB0604",
                    b.rows[0].5,
                    format!(
                        "{} `{}`",
                        lang.t(
                            "initial state not declared; assuming the first row's state",
                            "初期状態が宣言されていないため、最初の行の状態とみなします:"
                        ),
                        b.rows[0].0
                    ),
                )
                .req(req.as_deref())
                .help(lang.t(
                    "declare it next to the table: `Initial: <state>`",
                    "表の近くで宣言してください: `初期状態: <状態>`",
                )),
            );
            (resolve(&b.rows[0].0, &variants), None)
        }
    };
    let mut terminal = Vec::new();
    for (s, l) in &b.terminal {
        match resolve(s, &variants) {
            Some(id) => {
                if !terminal.contains(&id) {
                    terminal.push(id)
                }
            }
            None => diags.push(
                Diagnostic::error(
                    "RB0607",
                    *l,
                    format!(
                        "{} `{s}`",
                        lang.t("terminal state is not a state of the machine:", "終了状態が状態の一覧にありません:")
                    ),
                )
                .req(req.as_deref()),
            ),
        }
    }
    let mut local = HashSet::new();
    let mut event_ids: Vec<(String, String)> = Vec::new();
    let mut transitions = Vec::new();
    for (k, (from, ev, ev_alias, to, guard, l)) in b.rows.iter().enumerate() {
        let f = resolve(from, &variants)?;
        let t = resolve(to, &variants)?;
        let key = norm(ev);
        let eid = match event_ids.iter().find(|(k2, _)| *k2 == key) {
            Some((_, id)) => id.clone(),
            None => {
                let id = if ev.is_empty() {
                    ident::local_ident("", None, &format!("to_{}", t.to_lowercase()), &mut local)
                } else {
                    ident::local_ident(ev, ev_alias.as_deref(), &format!("event{}", k + 1), &mut local)
                };
                event_ids.push((key, id.clone()));
                id
            }
        };
        transitions.push(Transition {
            from: f,
            event: if ev.is_empty() { format!("→ {to}") } else { ev.clone() },
            event_ident: eid,
            to: t,
            guard: guard.clone(),
            line: *l,
        });
    }
    // Nondeterminism: the same state and event lead to different states
    // without distinguishing guards.
    for (i, a) in transitions.iter().enumerate() {
        for bb in transitions.iter().skip(i + 1) {
            if a.from == bb.from && a.event_ident == bb.event_ident && a.to != bb.to {
                let guarded = a.guard.is_some() && bb.guard.is_some() && a.guard != bb.guard;
                if !guarded {
                    let lab = |id: &str| variants.iter().find(|v| v.ident == id).map(|v| v.label.clone()).unwrap_or_default();
                    diags.push(
                        Diagnostic::error(
                            "RB0601",
                            bb.line,
                            format!(
                                "{} `{}` + `{}` → `{}` / `{}`",
                                lang.t("nondeterministic transition:", "遷移が一意に決まりません:"),
                                lab(&a.from),
                                bb.event,
                                lab(&a.to),
                                lab(&bb.to)
                            ),
                        )
                        .req(req.as_deref())
                        .related(a.line, lang.t("the other transition", "もう一方の遷移"))
                        .help(lang.t(
                            "add a distinguishing guard (condition column) or merge the rows",
                            "区別できる条件（条件列）を書くか、行をまとめてください",
                        )),
                    );
                }
            }
        }
    }
    for t in &transitions {
        if terminal.contains(&t.from) {
            let lab = variants.iter().find(|v| v.ident == t.from).map(|v| v.label.clone()).unwrap_or_default();
            diags.push(
                Diagnostic::warning(
                    "RB0606",
                    t.line,
                    format!(
                        "{} `{lab}`",
                        lang.t("terminal state has an outgoing transition:", "終了状態から遷移が出ています:")
                    ),
                )
                .req(req.as_deref()),
            );
        }
    }
    types.push(TypeDef {
        name: format!("{label} state"),
        ident: state_type.clone(),
        kind: TypeKind::Enum { variants: variants.clone() },
        line,
        origin: Origin::Inferred,
    });
    Some(Machine {
        name: label,
        ident,
        line,
        requirement: req,
        section,
        state_type,
        states: variants,
        initial,
        terminal,
        transitions,
        source: source.to_string(),
        otherwise: decl.otherwise.clone(),
        verdict: None,
        initial_line,
        initial_assumed,
        nested,
    })
}

fn expand_states(cell: &str) -> Vec<(String, Option<String>)> {
    let t = cell.trim();
    if cells::is_wildcard(t) {
        return vec![("*".to_string(), None)];
    }
    let mut parts = vec![t.to_string()];
    for sep in [",", "、", "，", " / ", "／", "|"] {
        parts = parts.iter().flat_map(|p| p.split(sep).map(str::to_string).collect::<Vec<_>>()).collect();
    }
    parts
        .into_iter()
        .map(|p| p.trim().trim_matches('`').to_string())
        .filter(|p| !p.is_empty())
        .map(|p| ident::split_alias(&p))
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub fn build_machine_table(
    rt: &RawTable,
    decls: &BTreeMap<usize, SectionDecl>,
    ids: &mut Idents,
    types: &mut Vec<TypeDef>,
    taken: &mut HashSet<String>,
    lang: Lang,
    diags: &mut Vec<Diagnostic>,
) -> Option<Machine> {
    let t = &rt.table;
    let (fc, ec, tc, gc) = transition_columns(&t.header)?;
    let mut b = MachineBuilder {
        states: Vec::new(),
        rows: Vec::new(),
        initial: None,
        terminal: Vec::new(),
    };
    let mut pending: Vec<(Vec<(String, Option<String>)>, String, Option<String>, String, Option<String>, usize)> = Vec::new();
    for row in &t.rows {
        let cell = |i: usize| row.cells.get(i).map(|c| c.plain()).unwrap_or_default();
        let froms = expand_states(&cell(fc));
        let (to, to_alias) = ident::split_alias(cell(tc).trim().trim_matches('`'));
        let (ev, ev_alias) = ec.map(|i| ident::split_alias(cell(i).trim().trim_matches('`'))).unwrap_or_default();
        let guard = gc.map(cell).map(|g| g.trim().to_string()).filter(|g| !g.is_empty() && !cells::is_wildcard(g));
        if to.is_empty() {
            diags.push(Diagnostic::error("RB0505", row.line, lang.t("transition row has no target state", "遷移先の状態が空です")).req(rt.req.as_deref()));
            continue;
        }
        for (f, a) in &froms {
            if f != "*" {
                b.state(f, a.clone());
            }
        }
        b.state(&to, to_alias);
        pending.push((froms, ev, ev_alias, to, guard, row.line));
    }
    for (froms, ev, ev_alias, to, guard, line) in pending {
        for (f, _) in froms {
            if f == "*" {
                let all: Vec<String> = b.states.iter().map(|(l, _)| l.clone()).collect();
                for s in all {
                    b.rows.push((s, ev.clone(), ev_alias.clone(), to.clone(), guard.clone(), line));
                }
            } else {
                b.rows.push((f, ev.clone(), ev_alias.clone(), to.clone(), guard.clone(), line));
            }
        }
    }
    let name = rt.caption.clone().or(rt.heading.clone()).unwrap_or_else(|| "Machine".into());
    finish_machine(
        b,
        &name,
        t.line,
        rt.section,
        rt.req.clone(),
        "table",
        rt.nested,
        decls,
        ids,
        types,
        taken,
        lang,
        diags,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_machine_mermaid(
    rm: &RawMermaid,
    decls: &BTreeMap<usize, SectionDecl>,
    ids: &mut Idents,
    types: &mut Vec<TypeDef>,
    taken: &mut HashSet<String>,
    lang: Lang,
    diags: &mut Vec<Diagnostic>,
) -> Option<Machine> {
    static T: OnceLock<Regex> = OnceLock::new();
    let tr = T.get_or_init(|| Regex::new(r"^(\[\*\]|[^\s:]+)\s*-->\s*(\[\*\]|[^\s:]+)\s*(?::\s*(.*))?$").unwrap());
    static S: OnceLock<Regex> = OnceLock::new();
    let st = S.get_or_init(|| Regex::new(r#"^state\s+"([^"]+)"\s+as\s+(\S+)"#).unwrap());
    let mut labels: BTreeMap<String, String> = BTreeMap::new();
    for l in rm.text.lines() {
        if let Some(c) = st.captures(l.trim()) {
            labels.insert(c[2].to_string(), c[1].to_string());
        }
    }
    let mut b = MachineBuilder {
        states: Vec::new(),
        rows: Vec::new(),
        initial: None,
        terminal: Vec::new(),
    };
    let named = |id: &str, labels: &BTreeMap<String, String>| -> (String, Option<String>) {
        match labels.get(id) {
            Some(l) => (l.clone(), Some(id.to_string())),
            None => (id.to_string(), None),
        }
    };
    for (i, raw) in rm.text.lines().enumerate() {
        let line = rm.body_line + i;
        let l = raw.trim();
        if l.is_empty()
            || l.starts_with("%%")
            || l.starts_with("stateDiagram")
            || l.starts_with("direction")
            || l.starts_with("note")
            || l.starts_with("classDef")
            || l.starts_with("class ")
            || l == "}"
        {
            continue;
        }
        let Some(c) = tr.captures(l) else { continue };
        let a = c[1].to_string();
        let z = c[2].to_string();
        let ev = c.get(3).map(|m| m.as_str().trim().to_string()).unwrap_or_default();
        match (a.as_str(), z.as_str()) {
            ("[*]", "[*]") => {}
            ("[*]", s) => {
                let (lab, al) = named(s, &labels);
                b.state(&lab, al.clone());
                if b.initial.is_none() {
                    b.initial = Some((al.map(|a| format!("{lab} ({a})")).unwrap_or(lab), line));
                }
            }
            (s, "[*]") => {
                let (lab, al) = named(s, &labels);
                b.state(&lab, al);
                b.terminal.push((lab, line));
            }
            (s, t) => {
                let (fl, fa) = named(s, &labels);
                let (tl, ta) = named(t, &labels);
                b.state(&fl, fa);
                b.state(&tl, ta);
                let (el, ea) = ident::split_alias(&ev);
                b.rows.push((fl, el, ea, tl, None, line));
            }
        }
    }
    if b.rows.is_empty() {
        return None;
    }
    let name = rm.heading.clone().unwrap_or_else(|| "Machine".into());
    finish_machine(
        b,
        &name,
        rm.body_line.saturating_sub(1),
        rm.section,
        rm.req.clone(),
        "mermaid",
        rm.nested,
        decls,
        ids,
        types,
        taken,
        lang,
        diags,
    )
}
