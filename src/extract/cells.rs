//! Table cells → patterns. Accepts how people actually write decision tables
//! in Japanese and English: `0〜999`, `1,000円以上`, `>= 10`, `10 or more`,
//! `任意`, `-`, `○/×`, `Free, Pro`, `無料 (Free)`.

use crate::text::nfkc;

#[derive(Clone, Debug, PartialEq)]
pub enum RawPat {
    Any,
    Int(i64),
    /// A decimal number meta-lang cannot represent.
    Decimal(String),
    Bool(bool),
    /// Inclusive bounds.
    Range(Option<i64>, Option<i64>),
    Label(String, Option<String>),
    Str(String),
    Expr(String),
    Alt(Vec<RawPat>),
}

impl RawPat {
    pub fn is_numeric(&self) -> bool {
        match self {
            RawPat::Int(_) | RawPat::Range(..) | RawPat::Decimal(_) => true,
            RawPat::Alt(v) => v.iter().all(|p| p.is_numeric() || *p == RawPat::Any),
            _ => false,
        }
    }

    pub fn is_bool(&self) -> bool {
        match self {
            RawPat::Bool(_) => true,
            RawPat::Alt(v) => v.iter().all(RawPat::is_bool),
            _ => false,
        }
    }

    pub fn labels(&self) -> Vec<(String, Option<String>)> {
        match self {
            RawPat::Label(l, a) => vec![(l.clone(), a.clone())],
            RawPat::Alt(v) => v.iter().flat_map(RawPat::labels).collect(),
            _ => Vec::new(),
        }
    }

    pub fn is_label(&self) -> bool {
        match self {
            RawPat::Label(..) => true,
            RawPat::Alt(v) => v.iter().all(RawPat::is_label),
            _ => false,
        }
    }

    pub fn ints(&self) -> Vec<i64> {
        match self {
            RawPat::Int(n) => vec![*n],
            RawPat::Range(a, b) => a.iter().chain(b.iter()).copied().collect(),
            RawPat::Alt(v) => v.iter().flat_map(RawPat::ints).collect(),
            _ => Vec::new(),
        }
    }
}

const WILDCARDS: &[&str] = &[
    "",
    "-",
    "–",
    "—",
    "―",
    "−",
    "ー",
    "*",
    "_",
    "任意",
    "any",
    "(any)",
    "n/a",
    "na",
    "問わない",
    "不問",
    "全て",
    "すべて",
    "*any*",
    "don't care",
    "dont care",
    "—任意",
];

const TRUE_WORDS: &[&str] = &["true", "yes", "y", "はい", "あり", "有", "有り", "○", "◯", "〇", "✓", "✔", "on", "真", "する"];
const FALSE_WORDS: &[&str] = &["false", "no", "n", "いいえ", "なし", "無", "無し", "×", "✗", "✘", "off", "偽", "しない"];

pub fn is_wildcard(s: &str) -> bool {
    let n = nfkc(s).trim().to_lowercase();
    // `(任意)`, `（問わない）`, `[any]`: the same words in brackets.
    let inner = n.trim_start_matches(['(', '[']).trim_end_matches([')', ']']).trim();
    WILDCARDS.contains(&n.as_str()) || WILDCARDS.contains(&inner)
}

pub fn bool_word(s: &str) -> Option<bool> {
    let n = s.trim().to_lowercase();
    if TRUE_WORDS.contains(&n.as_str()) {
        Some(true)
    } else if FALSE_WORDS.contains(&n.as_str()) {
        Some(false)
    } else {
        None
    }
}

/// Remove thousands separators (`1,000` → `1000`) without touching list commas.
pub fn strip_thousands(s: &str) -> String {
    let cs: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for i in 0..cs.len() {
        if cs[i] == ',' && i > 0 && cs[i - 1].is_ascii_digit() {
            let digits = cs[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
            if digits == 3 {
                continue;
            }
        }
        out.push(cs[i]);
    }
    out
}

/// Operator words that may follow a number (checked before unit letters).
const SUFFIX_OPS: &[&str] = &[
    "以上",
    "以下",
    "未満",
    "超",
    "を超える",
    "を超え",
    "より大きい",
    "より小さい",
    "より多い",
    "より少ない",
    "まで",
    "以内",
    "から",
    "〜",
    "~",
    "～",
];

/// Parse a (possibly signed, possibly decimal) number at the start of `s`.
/// Returns (number text, rest).
fn number_prefix(s: &str) -> Option<(&str, &str)> {
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        i += 1;
    }
    let ds = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i == ds {
        return None;
    }
    if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    // `_` digit separators (`10_000`).
    while i + 1 < b.len() && b[i] == b'_' && b[i + 1].is_ascii_digit() {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    Some((&s[..i], &s[i..]))
}

/// A unit right after a number: letters (any script) or `%`, stopping at
/// operator words.
fn unit_prefix(s: &str) -> (&str, &str) {
    let mut end = 0;
    let rest = s;
    for (i, c) in rest.char_indices() {
        let tail = &rest[i..];
        if SUFFIX_OPS.iter().any(|op| tail.starts_with(op)) {
            break;
        }
        if c.is_alphabetic() || c == '%' || c == '円' || c == '¥' || c == '$' {
            // English words like `or`, `to`, `and` are not units.
            let word: String = tail.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            if !word.is_empty() && matches!(word.to_lowercase().as_str(), "or" | "to" | "and" | "more" | "less" | "fewer" | "and_up") && i == end {
                break;
            }
            end = i + c.len_utf8();
            if end > 16 {
                break;
            }
        } else {
            break;
        }
    }
    (&s[..end], &s[end..])
}

fn parse_num(t: &str) -> Result<i64, String> {
    let clean: String = t.chars().filter(|&c| c != '_' && c != '+').collect();
    if clean.contains('.') {
        return Err(t.to_string());
    }
    clean.parse::<i64>().map_err(|_| t.to_string())
}

/// Parse a numeric pattern. Returns `None` if `s` is not numeric.
/// `unit` receives the unit written next to the number(s), if any.
pub fn parse_numeric(s: &str, unit: &mut Option<String>) -> Option<RawPat> {
    let s = strip_thousands(&nfkc(s));
    let s = s.trim();
    // A currency sign before the number is the column's unit: `¥1,000`, `$5`.
    let s = match s.strip_prefix(['¥', '￥', '$', '€', '£']) {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => {
            let sign = &s[..s.len() - rest.len()];
            set_unit(
                unit,
                match sign {
                    "$" => "USD",
                    "€" => "EUR",
                    "£" => "GBP",
                    _ => "円",
                },
            );
            rest
        }
        _ => s,
    };
    let lower = s.to_lowercase();

    // Prefix comparisons: `>= 10`, `≥10`, `< 5`.
    for (op, kind) in [
        (">=", "ge"),
        ("≥", "ge"),
        ("=>", "ge"),
        ("<=", "le"),
        ("≤", "le"),
        ("=<", "le"),
        ("!=", "ne"),
        ("≠", "ne"),
        (">", "gt"),
        ("<", "lt"),
    ] {
        if let Some(rest) = s.strip_prefix(op) {
            let rest = rest.trim();
            let (num, tail) = number_prefix(rest)?;
            let (u, tail) = unit_prefix(tail);
            if !tail.trim().is_empty() {
                return None;
            }
            set_unit(unit, u);
            let n = match parse_num(num) {
                Ok(n) => n,
                Err(t) => return Some(RawPat::Decimal(t)),
            };
            return Some(match kind {
                "ge" => RawPat::Range(Some(n), None),
                "gt" => RawPat::Range(Some(n.checked_add(1)?), None),
                "le" => RawPat::Range(None, Some(n)),
                "lt" => RawPat::Range(None, Some(n.checked_sub(1)?)),
                _ => return None, // `!=` is expressed by other rows
            });
        }
    }

    // English prefix words.
    for (w, kind) in [
        ("at least ", "ge"),
        ("no less than ", "ge"),
        ("no fewer than ", "ge"),
        ("min ", "ge"),
        ("minimum ", "ge"),
        ("over ", "gt"),
        ("above ", "gt"),
        ("more than ", "gt"),
        ("greater than ", "gt"),
        ("at most ", "le"),
        ("no more than ", "le"),
        ("up to ", "le"),
        ("max ", "le"),
        ("maximum ", "le"),
        ("under ", "lt"),
        ("below ", "lt"),
        ("less than ", "lt"),
        ("fewer than ", "lt"),
        ("最大", "le"),
        ("最小", "ge"),
        ("上限", "le"),
        ("下限", "ge"),
    ] {
        if lower.starts_with(w) {
            let rest = s[w.len()..].trim();
            let (num, tail) = number_prefix(rest)?;
            let (u, tail) = unit_prefix(tail);
            if !tail.trim().is_empty() {
                return None;
            }
            set_unit(unit, u);
            let n = match parse_num(num) {
                Ok(n) => n,
                Err(t) => return Some(RawPat::Decimal(t)),
            };
            return Some(match kind {
                "ge" => RawPat::Range(Some(n), None),
                "gt" => RawPat::Range(Some(n.checked_add(1)?), None),
                "le" => RawPat::Range(None, Some(n)),
                _ => RawPat::Range(None, Some(n.checked_sub(1)?)),
            });
        }
    }

    // Two-sided `a..=b` / `a..b`.
    if let Some((a, b)) = s.split_once("..") {
        let (incl, b) = match b.strip_prefix('=') {
            Some(b) => (true, b),
            None => (false, b),
        };
        let (na, ta) = number_prefix(a.trim())?;
        let (ua, ta) = unit_prefix(ta);
        let (nb, tb) = number_prefix(b.trim())?;
        let (ub, tb) = unit_prefix(tb);
        if !ta.trim().is_empty() || !tb.trim().is_empty() {
            return None;
        }
        set_unit(unit, if ub.is_empty() { ua } else { ub });
        let (lo, hi) = match (parse_num(na), parse_num(nb)) {
            (Ok(x), Ok(y)) => (x, y),
            (Err(t), _) | (_, Err(t)) => return Some(RawPat::Decimal(t)),
        };
        return Some(RawPat::Range(Some(lo), Some(if incl { hi } else { hi.checked_sub(1)? })));
    }

    // Number first.
    let (num, tail) = number_prefix(s)?;
    let (u, tail) = unit_prefix(tail);
    let tail_t = tail.trim();
    let n = match parse_num(num) {
        Ok(n) => n,
        Err(t) => {
            set_unit(unit, u);
            return if tail_t.is_empty() { Some(RawPat::Decimal(t)) } else { None };
        }
    };
    if tail_t.is_empty() {
        set_unit(unit, u);
        return Some(RawPat::Int(n));
    }
    let tl = tail_t.to_lowercase();
    // `10+`
    if tail_t == "+" {
        set_unit(unit, u);
        return Some(RawPat::Range(Some(n), None));
    }
    // Suffix operators, possibly followed by a second bound: `10以上20未満`.
    let suffix: &[(&str, &str)] = &[
        ("以上", "ge"),
        ("以下", "le"),
        ("未満", "lt"),
        ("を超える", "gt"),
        ("を超え", "gt"),
        ("超", "gt"),
        ("より大きい", "gt"),
        ("より多い", "gt"),
        ("より小さい", "lt"),
        ("より少ない", "lt"),
        ("以内", "le"),
        ("まで", "le"),
        ("or more", "ge"),
        ("or greater", "ge"),
        ("or higher", "ge"),
        ("or above", "ge"),
        ("and up", "ge"),
        ("and above", "ge"),
        ("or less", "le"),
        ("or fewer", "le"),
        ("or lower", "le"),
        ("or below", "le"),
        ("and under", "le"),
        ("and below", "le"),
    ];
    for (w, kind) in suffix {
        if tl.starts_with(w) {
            set_unit(unit, u);
            let after = tail_t[w.len()..].trim();
            let first = match *kind {
                "ge" => (Some(n), None),
                "gt" => (Some(n.checked_add(1)?), None),
                "le" => (None, Some(n)),
                _ => (None, Some(n.checked_sub(1)?)),
            };
            if after.is_empty() {
                return Some(RawPat::Range(first.0, first.1));
            }
            // Second bound (`10以上20未満`, `10超20以下`).
            let after = after.trim_start_matches(['、', ',', ' ']).trim();
            let (num2, t2) = number_prefix(after)?;
            let (u2, t2) = unit_prefix(t2);
            set_unit(unit, u2);
            let m = parse_num(num2).ok()?;
            let t2l = t2.trim().to_lowercase();
            let second = match t2l.as_str() {
                "以下" | "まで" | "以内" | "or less" | "or fewer" => (None, Some(m)),
                "未満" | "より小さい" => (None, Some(m.checked_sub(1)?)),
                "以上" => (Some(m), None),
                "超" => (Some(m.checked_add(1)?), None),
                _ => return None,
            };
            let lo = first.0.or(second.0);
            let hi = first.1.or(second.1);
            return Some(RawPat::Range(lo, hi));
        }
    }
    // Ranges `a〜b`, `a~b`, `a-b`, `a to b`, `aからb`.
    for sep in ["〜", "～", "~", "から", " to ", "-", "–", "—"] {
        if let Some(rest) = tail_t.strip_prefix(sep.trim()).filter(|_| tail_t.starts_with(sep.trim())) {
            let rest = rest.trim();
            let (num2, t2) = number_prefix(rest)?;
            if num2.starts_with('-') && sep == "-" {
                return None;
            }
            let (u2, t2) = unit_prefix(t2);
            let t2 = t2.trim();
            if !(t2.is_empty() || t2 == "まで" || t2 == "の範囲" || t2 == "の間") {
                return None;
            }
            set_unit(unit, if u2.is_empty() { u } else { u2 });
            let m = match parse_num(num2) {
                Ok(m) => m,
                Err(t) => return Some(RawPat::Decimal(t)),
            };
            return Some(RawPat::Range(Some(n), Some(m)));
        }
    }
    let _ = tl;
    None
}

fn set_unit(unit: &mut Option<String>, u: &str) {
    let u = u.trim();
    if !u.is_empty() && unit.is_none() {
        *unit = Some(u.to_string());
    }
}

fn split_alternatives(s: &str) -> Vec<String> {
    let s = strip_thousands(s);
    let mut parts = vec![s.clone()];
    for sep in [",", "、", "，", " or ", " / ", "／", "|", "または", "もしくは", "又は"] {
        let mut next = Vec::new();
        for p in parts {
            for q in p.split(sep) {
                next.push(q.to_string());
            }
        }
        parts = next;
    }
    // ` or ` inside `10 or more` must not split the pattern.
    let joined_ok = parts.iter().all(|p| {
        let t = p.trim().to_lowercase();
        !(t.starts_with("more")
            || t.starts_with("less")
            || t.starts_with("fewer")
            || t.starts_with("greater")
            || t.starts_with("higher")
            || t.starts_with("lower")
            || t.starts_with("above")
            || t.starts_with("below"))
    });
    if !joined_ok {
        return vec![s];
    }
    parts.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// Parse a cell. `code` is the cell's content when it is a single code span.
pub fn parse_cell(text: &str, code: Option<&str>, unit: &mut Option<String>) -> RawPat {
    if let Some(c) = code {
        let c = c.trim();
        if crate::ident::is_ident(c) {
            return RawPat::Label(c.to_string(), Some(c.to_string()));
        }
        return RawPat::Expr(c.to_string());
    }
    let t = text.trim().trim_matches('*').trim();
    if is_wildcard(t) {
        return RawPat::Any;
    }
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        return RawPat::Str(t[1..t.len() - 1].to_string());
    }
    if let Some(p) = parse_numeric(t, unit) {
        return p;
    }
    if let Some(b) = bool_word(t) {
        return RawPat::Bool(b);
    }
    let alts = split_alternatives(t);
    if alts.len() > 1 {
        let mut v = Vec::new();
        for a in alts {
            v.push(parse_cell(&a, None, unit));
        }
        return RawPat::Alt(v);
    }
    let (label, alias) = crate::ident::split_alias(t);
    RawPat::Label(label, alias)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> RawPat {
        let mut u = None;
        parse_cell(s, None, &mut u)
    }

    fn pu(s: &str) -> (RawPat, Option<String>) {
        let mut u = None;
        let r = parse_cell(s, None, &mut u);
        (r, u)
    }

    #[test]
    fn numbers_and_ranges() {
        assert_eq!(p("42"), RawPat::Int(42));
        assert_eq!(p("1,000"), RawPat::Int(1000));
        assert_eq!(p("１０００"), RawPat::Int(1000));
        assert_eq!(p("0..=999"), RawPat::Range(Some(0), Some(999)));
        assert_eq!(p("0..1000"), RawPat::Range(Some(0), Some(999)));
        assert_eq!(p("0〜999"), RawPat::Range(Some(0), Some(999)));
        assert_eq!(p("0-999"), RawPat::Range(Some(0), Some(999)));
        assert_eq!(pu("1,000円以上"), (RawPat::Range(Some(1000), None), Some("円".into())));
        assert_eq!(p("999以下"), RawPat::Range(None, Some(999)));
        assert_eq!(p("1000未満"), RawPat::Range(None, Some(999)));
        assert_eq!(p("10超"), RawPat::Range(Some(11), None));
        assert_eq!(p(">= 10"), RawPat::Range(Some(10), None));
        assert_eq!(p("≤5"), RawPat::Range(None, Some(5)));
        assert_eq!(p("10 or more"), RawPat::Range(Some(10), None));
        assert_eq!(p("at most 3"), RawPat::Range(None, Some(3)));
        assert_eq!(p("10以上20未満"), RawPat::Range(Some(10), Some(19)));
        assert_eq!(pu("30日以内"), (RawPat::Range(None, Some(30)), Some("日".into())));
        assert_eq!(p("1.5"), RawPat::Decimal("1.5".into()));
        assert_eq!(p("-5"), RawPat::Int(-5));
    }

    #[test]
    fn wildcards_bools_labels() {
        assert_eq!(p("-"), RawPat::Any);
        assert_eq!(p("任意"), RawPat::Any);
        assert_eq!(p(""), RawPat::Any);
        assert_eq!(p("○"), RawPat::Bool(true));
        assert_eq!(p("いいえ"), RawPat::Bool(false));
        assert_eq!(p("無料 (Free)"), RawPat::Label("無料".into(), Some("Free".into())));
        assert_eq!(
            p("Free, Pro"),
            RawPat::Alt(vec![RawPat::Label("Free".into(), None), RawPat::Label("Pro".into(), None)])
        );
        assert_eq!(p("\"text\""), RawPat::Str("text".into()));
        let mut u = None;
        assert_eq!(parse_cell("x", Some("amount / 10"), &mut u), RawPat::Expr("amount / 10".into()));
        assert_eq!(parse_cell("x", Some("Free"), &mut u), RawPat::Label("Free".into(), Some("Free".into())));
    }
}
