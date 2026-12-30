//! Numeric constraints stated in prose: `パスワードは8文字以上`,
//! `レスポンスは200ms以内とする`, `Passwords MUST be at least 8 characters`,
//! `The timeout MUST NOT exceed 30 s`. Two constraints on the same subject
//! whose intervals do not intersect are a contradiction.

use regex::Regex;
use std::sync::OnceLock;

use crate::extract::cells::strip_thousands;
use crate::ir::{Bound, Constraint};
use crate::text::nfkc;

/// (family, canonical unit, factor to canonical) for convertible units.
pub fn unit_family(u: &str) -> (String, f64) {
    let l = u.trim().to_lowercase();
    let time = |f: f64| ("ms".to_string(), f);
    let size = |f: f64| ("B".to_string(), f);
    match l.as_str() {
        "ms" | "ミリ秒" | "msec" | "millisecond" | "milliseconds" => time(1.0),
        "s" | "sec" | "secs" | "second" | "seconds" | "秒" | "秒間" => time(1000.0),
        "min" | "mins" | "minute" | "minutes" | "分" | "分間" => time(60_000.0),
        "h" | "hr" | "hrs" | "hour" | "hours" | "時間" => time(3_600_000.0),
        "日" | "日間" | "day" | "days" => time(86_400_000.0),
        "b" | "byte" | "bytes" | "バイト" => size(1.0),
        "kb" | "kib" | "kilobyte" | "kilobytes" => size(1024.0),
        "mb" | "mib" | "megabyte" | "megabytes" => size(1024.0 * 1024.0),
        "gb" | "gib" | "gigabyte" | "gigabytes" => size(1024.0 * 1024.0 * 1024.0),
        "文字" | "char" | "chars" | "character" | "characters" => ("chars".to_string(), 1.0),
        "回" | "time" | "times" => ("times".to_string(), 1.0),
        "円" | "yen" | "jpy" => ("JPY".to_string(), 1.0),
        "%" | "percent" | "パーセント" => ("%".to_string(), 1.0),
        "" => (String::new(), 1.0),
        other => (other.to_string(), 1.0),
    }
}

const NUM: &str = r"(-?\d+(?:\.\d+)?)";
const UNIT: &str = r"(?:\s*(ms|ミリ秒|秒間|秒|分間|分|時間|日間|日|[kKmMgG]i?[bB]|バイト|文字|回|件|個|人|円|%|パーセント|桁|行|ヶ月|か月|カ月|年|歳|点|枚|ページ|tokens?|req/s|rps|ms\b|s\b|sec(?:onds?)?\b|min(?:utes?)?\b|hours?\b|h\b|days?\b|bytes?\b|characters?\b|chars?\b|times\b|items?\b|requests?\b|users?\b|digits?\b|lines?\b))?";

struct Pat {
    re: Regex,
    kind: Kind,
}

#[derive(Clone, Copy)]
enum Kind {
    JaSuffix,
    JaPrefixMax,
    JaPrefixMin,
    JaRange,
    JaBoth,
    JaExact,
    En,
}

fn patterns() -> &'static [Pat] {
    static P: OnceLock<Vec<Pat>> = OnceLock::new();
    P.get_or_init(|| {
        let subj_ja = r"([^、。,，\s「」『』()（）]{1,30}?)";
        let mk = |re: String, kind: Kind| Pat {
            re: Regex::new(&re).unwrap(),
            kind,
        };
        vec![
            mk(format!(r"{subj_ja}(?:は|を|が)\s*{NUM}{UNIT}\s*以上\s*{NUM}{UNIT}\s*(以下|未満|以内)"), Kind::JaBoth),
            mk(format!(r"{subj_ja}(?:は|を|が)\s*{NUM}{UNIT}\s*(?:〜|～|~|から)\s*{NUM}{UNIT}"), Kind::JaRange),
            mk(format!(r"{subj_ja}(?:は|を|が)\s*(?:最大|最長|最多|上限)\s*{NUM}{UNIT}"), Kind::JaPrefixMax),
            mk(format!(r"{subj_ja}(?:は|を|が)\s*(?:最小|最短|最低|下限|少なくとも)\s*{NUM}{UNIT}"), Kind::JaPrefixMin),
            mk(format!(r"{subj_ja}(?:は|を|が)\s*{NUM}{UNIT}\s*(以上|以下|未満|を超え|超|以内|まで)"), Kind::JaSuffix),
            mk(format!(r"{subj_ja}(?:は|を)\s*{NUM}{UNIT}\s*(?:と|に)(?:する|設定する|固定する)"), Kind::JaExact),
            mk(format!(r"(?i)\b((?:the\s+)?[a-z][a-z0-9 _-]{{0,40}}?)\s+(?:MUST|SHALL|SHOULD|must|shall|should)(\s+not|\s+NOT)?\s+(?:[a-z]+\s+){{0,3}}?(at least|at most|no more than|no less than|no fewer than|fewer than|less than|more than|greater than|longer than|shorter than|exceed|exactly|within|up to|under|over|below|above|between)\s+{NUM}{UNIT}(?:\s+and\s+{NUM}{UNIT})?"), Kind::En),
        ]
    })
}

fn f(s: &str) -> Option<f64> {
    s.parse::<f64>().ok()
}

fn incl(v: f64) -> Option<Bound> {
    Some(Bound { value: v, inclusive: true })
}

fn excl(v: f64) -> Option<Bound> {
    Some(Bound { value: v, inclusive: false })
}

/// Negate a one-sided constraint (`MUST NOT exceed 30` → `<= 30`).
fn negate(lower: Option<Bound>, upper: Option<Bound>) -> (Option<Bound>, Option<Bound>) {
    match (lower, upper) {
        (Some(l), None) => (
            None,
            Some(Bound {
                value: l.value,
                inclusive: !l.inclusive,
            }),
        ),
        (None, Some(u)) => (
            Some(Bound {
                value: u.value,
                inclusive: !u.inclusive,
            }),
            None,
        ),
        other => other, // two-sided negation is not an interval; keep as written
    }
}

fn clean_subject(s: &str) -> String {
    let mut s = s.trim().to_string();
    for p in ["the ", "The ", "a ", "an ", "each ", "every ", "all "] {
        if let Some(r) = s.strip_prefix(p) {
            s = r.to_string();
        }
    }
    // Drop a leading condition (`〜の場合` / `〜とき`) that the regex may include.
    for sep in ["場合", "とき"] {
        if let Some(pos) = s.rfind(sep) {
            s = s[pos + sep.len()..].to_string();
        }
    }
    s.trim().trim_start_matches(['の', 'で']).trim().to_string()
}

pub fn subject_key(subject: &str, unit: Option<&str>) -> String {
    let fam = unit.map(|u| unit_family(u).0).unwrap_or_default();
    let s = nfkc(subject).to_lowercase();
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if fam.is_empty() {
        s
    } else {
        format!("{s}@{fam}")
    }
}

/// Extract constraints from one sentence. `negative` is the polarity of the
/// sentence's normative keyword.
pub fn extract(sentence: &str, negative: bool, line: usize, req: Option<&str>) -> Vec<Constraint> {
    let s = strip_thousands(&nfkc(sentence));
    let mut out = Vec::new();
    let mut taken: Vec<(usize, usize)> = Vec::new();
    for p in patterns() {
        for c in p.re.captures_iter(&s) {
            let m = c.get(0).unwrap();
            if taken.iter().any(|&(a, b)| m.start() < b && a < m.end()) {
                continue;
            }
            let g = |i: usize| c.get(i).map(|x| x.as_str()).unwrap_or("");
            let subject = clean_subject(g(1));
            if subject.is_empty() || subject.chars().count() > 30 {
                continue;
            }
            let (mut lower, mut upper, unit): (Option<Bound>, Option<Bound>, String);
            match p.kind {
                Kind::JaBoth => {
                    lower = incl(f(g(2)).unwrap_or(f64::NAN));
                    let hv = f(g(4)).unwrap_or(f64::NAN);
                    upper = if g(6) == "未満" { excl(hv) } else { incl(hv) };
                    unit = if g(5).is_empty() { g(3) } else { g(5) }.to_string();
                }
                Kind::JaRange => {
                    lower = incl(f(g(2)).unwrap_or(f64::NAN));
                    upper = incl(f(g(4)).unwrap_or(f64::NAN));
                    unit = if g(5).is_empty() { g(3) } else { g(5) }.to_string();
                }
                Kind::JaPrefixMax => {
                    lower = None;
                    upper = incl(f(g(2)).unwrap_or(f64::NAN));
                    unit = g(3).to_string();
                }
                Kind::JaPrefixMin => {
                    lower = incl(f(g(2)).unwrap_or(f64::NAN));
                    upper = None;
                    unit = g(3).to_string();
                }
                Kind::JaSuffix => {
                    let v = f(g(2)).unwrap_or(f64::NAN);
                    unit = g(3).to_string();
                    (lower, upper) = match g(4) {
                        "以上" => (incl(v), None),
                        "超" | "を超え" => (excl(v), None),
                        "以下" | "以内" | "まで" => (None, incl(v)),
                        _ => (None, excl(v)), // 未満
                    };
                }
                Kind::JaExact => {
                    let v = f(g(2)).unwrap_or(f64::NAN);
                    lower = incl(v);
                    upper = incl(v);
                    unit = g(3).to_string();
                }
                Kind::En => {
                    let neg = !g(2).is_empty();
                    let v = f(g(4)).unwrap_or(f64::NAN);
                    unit = if g(7).is_empty() { g(5) } else { g(7) }.to_string();
                    (lower, upper) = match g(3).to_lowercase().as_str() {
                        "at least" | "no less than" | "no fewer than" => (incl(v), None),
                        "more than" | "greater than" | "longer than" | "over" | "above" => (excl(v), None),
                        "at most" | "no more than" | "within" | "up to" => (None, incl(v)),
                        "less than" | "fewer than" | "shorter than" | "under" | "below" => (None, excl(v)),
                        "exceed" => (excl(v), None),
                        "exactly" => (incl(v), incl(v)),
                        _ => (incl(v), incl(f(g(6)).unwrap_or(f64::NAN))), // between
                    };
                    if neg {
                        (lower, upper) = negate(lower, upper);
                    }
                }
            }
            if !matches!(p.kind, Kind::En) && negative {
                (lower, upper) = negate(lower, upper);
            }
            if lower.as_ref().is_some_and(|b| b.value.is_nan()) || upper.as_ref().is_some_and(|b| b.value.is_nan()) {
                continue;
            }
            taken.push((m.start(), m.end()));
            let unit = unit.trim().to_string();
            let unit_opt = (!unit.is_empty()).then_some(unit.clone());
            let (fam, _) = unit_family(&unit);
            out.push(Constraint {
                key: subject_key(&subject, unit_opt.as_deref()),
                subject,
                lower,
                upper,
                canonical_unit: (!fam.is_empty() && fam != unit).then_some(fam),
                unit: unit_opt,
                text: m.as_str().trim().to_string(),
                line,
                requirement: req.map(str::to_string),
            });
        }
    }
    out
}

/// Bounds converted to the canonical unit of their family.
pub fn canonical(c: &Constraint) -> (Option<Bound>, Option<Bound>) {
    let factor = c.unit.as_deref().map(|u| unit_family(u).1).unwrap_or(1.0);
    let conv = |b: &Option<Bound>| {
        b.as_ref().map(|b| Bound {
            value: b.value * factor,
            inclusive: b.inclusive,
        })
    };
    (conv(&c.lower), conv(&c.upper))
}

/// True when the two constraints cannot both hold.
pub fn conflicts(a: &Constraint, b: &Constraint) -> bool {
    let (al, au) = canonical(a);
    let (bl, bu) = canonical(b);
    let lo = max_lower(al, bl);
    let hi = min_upper(au, bu);
    match (lo, hi) {
        (Some(l), Some(u)) => l.value > u.value || (l.value == u.value && !(l.inclusive && u.inclusive)),
        _ => false,
    }
}

fn max_lower(a: Option<Bound>, b: Option<Bound>) -> Option<Bound> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if x.value > y.value || (x.value == y.value && !x.inclusive) { x } else { y }),
        (x, None) => x,
        (None, y) => y,
    }
}

fn min_upper(a: Option<Bound>, b: Option<Bound>) -> Option<Bound> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if x.value < y.value || (x.value == y.value && !x.inclusive) { x } else { y }),
        (x, None) => x,
        (None, y) => y,
    }
}

pub fn describe(c: &Constraint) -> String {
    let u = c.unit.clone().unwrap_or_default();
    // `8 characters`, but `8文字`, `500ms`, `10%`.
    let u = if u.chars().count() > 2 && u.chars().all(|ch| ch.is_ascii_alphabetic()) {
        format!(" {u}")
    } else {
        u
    };
    let fmt = |v: f64| {
        if v.fract() == 0.0 {
            format!("{}", v as i64)
        } else {
            format!("{v}")
        }
    };
    match (&c.lower, &c.upper) {
        (Some(l), Some(h)) if l.value == h.value => format!("= {}{u}", fmt(l.value)),
        (Some(l), Some(h)) => format!(
            "{}{}{u} .. {}{}{u}",
            if l.inclusive { "≥" } else { ">" },
            fmt(l.value),
            if h.inclusive { "≤" } else { "<" },
            fmt(h.value)
        ),
        (Some(l), None) => format!("{} {}{u}", if l.inclusive { "≥" } else { ">" }, fmt(l.value)),
        (None, Some(h)) => format!("{} {}{u}", if h.inclusive { "≤" } else { "<" }, fmt(h.value)),
        (None, None) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(s: &str, neg: bool) -> Constraint {
        let v = extract(s, neg, 1, None);
        assert_eq!(v.len(), 1, "{s}: {v:?}");
        v.into_iter().next().unwrap()
    }

    #[test]
    fn japanese() {
        let c = one("パスワードは8文字以上でなければならない。", false);
        assert_eq!(c.subject, "パスワード");
        assert_eq!(describe(&c), "≥ 8文字");
        let c = one("レスポンスタイムは200ms以内とする。", false);
        assert_eq!(describe(&c), "≤ 200ms");
        let c = one("リトライ回数は最大3回とする。", false);
        assert_eq!(describe(&c), "≤ 3回");
        let c = one("金額は1,000円を超えてはならない。", true);
        assert_eq!(describe(&c), "≤ 1000円");
        let c = one("ユーザー名は3〜20文字とする。", false);
        assert_eq!(describe(&c), "≥3文字 .. ≤20文字");
        let c = one("タイムアウトは30秒とする。", false);
        assert_eq!(describe(&c), "= 30秒");
    }

    #[test]
    fn english() {
        let c = one("Passwords MUST be at least 8 characters.", false);
        assert_eq!(c.subject, "Passwords");
        assert_eq!(describe(&c), "≥ 8 characters");
        let c = one("The timeout MUST NOT exceed 30 s.", true);
        assert_eq!(describe(&c), "≤ 30s");
        let c = one("The fee MUST be between 0 and 50.", false);
        assert_eq!(describe(&c), "≥0 .. ≤50");
    }

    #[test]
    fn conflict_with_units() {
        let a = one("タイムアウトは30秒以内とする。", false);
        let b = one("タイムアウトは60000ms以上とする。", false);
        assert_eq!(a.key, b.key);
        assert!(conflicts(&a, &b));
        let c = one("タイムアウトは10秒以上とする。", false);
        assert!(!conflicts(&a, &c));
    }
}
