//! Labels → meta-lang identifiers.
//!
//! meta-lang identifiers are ASCII; spec labels are often Japanese. A label may
//! carry an explicit ASCII alias in parentheses (`無料 (Free)`); otherwise an
//! ASCII label is used as written, and anything else gets a stable synthetic
//! name derived from its owner and position. The IR keeps both, so every
//! diagnostic is reported with the label the author wrote.

use std::collections::HashSet;

const KEYWORDS: &[&str] = &[
    "spec",
    "req",
    "type",
    "fn",
    "law",
    "let",
    "include",
    "decision",
    "machine",
    "state",
    "init",
    "action",
    "step",
    "require",
    "ensure",
    "invariant",
    "property",
    "transition",
    "reachable",
    "terminal",
    "verify",
    "bind",
    "true",
    "false",
    "if",
    "then",
    "else",
    "in",
    "match",
    "forall",
    "exists",
    "and",
    "or",
    "not",
    "implies",
    "iff",
    "Some",
    "None",
    "Int",
    "Bool",
    "Str",
    "List",
    "Set",
    "Map",
    "Option",
    "self",
    "old",
    "where",
    "with",
    "doc",
    "trace",
    "files",
    "file",
    "run",
    "cases",
    "json",
    "each",
    "as",
    "at",
    "policy",
    "tier",
    "protect",
    "base",
    "proof",
    "adr",
    "component",
    "waive",
    "layers",
    "added",
    "lines",
    "must",
    "contain",
    "import",
    "exists",
    "absent",
    "hint",
    "advisory",
    "per",
    "fair",
    "strong",
    "fault",
    "var",
    "await",
    "choose",
    "symmetric",
    "ephemeral",
    "expect",
    "always",
    "eventually",
    "leads_to",
    "until",
    "unless",
    "possibly",
    "enabled",
    "running",
    "len",
    "sum",
    "min",
    "max",
    "abs",
    "clamp",
];

pub fn is_keyword(s: &str) -> bool {
    KEYWORDS.contains(&s)
}

/// A valid, non-keyword meta-lang identifier without `-`.
pub fn is_ident(s: &str) -> bool {
    let mut cs = s.chars();
    match cs.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    cs.all(|c| c.is_ascii_alphanumeric() || c == '_') && !is_keyword(s)
}

/// A meta-lang requirement id (letters, digits, `_`, `-`; not starting with a digit).
pub fn sanitize_req_id(id: &str) -> String {
    let mut out: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, 'R');
    }
    out
}

/// Split `label (Alias)` / `label（Alias）` / `label [Alias]` into the label
/// and an ASCII alias. Non-identifier parentheses (`金額 (円)`) are kept as
/// part of the label and returned as a unit hint instead.
pub fn split_alias(raw: &str) -> (String, Option<String>) {
    let s = raw.trim();
    for (open, close) in [('(', ')'), ('（', '）'), ('[', ']')] {
        if s.ends_with(close) {
            if let Some(pos) = s.rfind(open) {
                let inner = s[pos + open.len_utf8()..s.len() - close.len_utf8()].trim();
                let inner = inner.trim_matches('`');
                // `plan: Plan` annotations are handled by the caller.
                let alias = inner.split(':').next().unwrap_or("").trim();
                if !alias.is_empty() && is_ident_like(alias) && pos > 0 {
                    let label = s[..pos].trim().to_string();
                    return (label, Some(alias.to_string()));
                }
            }
        }
    }
    (s.to_string(), None)
}

/// The `: Type` part of `label (name: Type)`.
pub fn annotation_type(raw: &str) -> Option<String> {
    let s = raw.trim();
    for (open, close) in [('(', ')'), ('（', '）'), ('[', ']')] {
        if s.ends_with(close) {
            if let Some(pos) = s.rfind(open) {
                let inner = s[pos + open.len_utf8()..s.len() - close.len_utf8()].trim();
                if let Some((_, ty)) = inner.split_once(':') {
                    let ty = ty.trim().trim_matches('`');
                    if !ty.is_empty() {
                        return Some(ty.to_string());
                    }
                }
            }
        }
    }
    None
}

fn is_ident_like(s: &str) -> bool {
    let mut cs = s.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && cs.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Global identifier registry (type names and enum variants share one
/// namespace in meta-lang).
#[derive(Default, Debug, Clone)]
pub struct Idents {
    used: HashSet<String>,
}

impl Idents {
    pub fn reserve(&mut self, s: &str) -> bool {
        self.used.insert(s.to_string())
    }

    pub fn is_used(&self, s: &str) -> bool {
        self.used.contains(s)
    }

    /// `base`, or `base2`, `base3`, ... if taken.
    pub fn fresh(&mut self, base: &str) -> String {
        let base = if is_ident(base) { base.to_string() } else { format!("{base}_") };
        if self.reserve(&base) {
            return base;
        }
        for n in 2.. {
            let cand = format!("{base}{n}");
            if self.reserve(&cand) {
                return cand;
            }
        }
        unreachable!()
    }

    /// An identifier for a type named `label`.
    pub fn type_ident(&mut self, label: &str, alias: Option<&str>, fallback: &str) -> String {
        let base = alias
            .map(|a| a.replace('-', "_"))
            .filter(|a| is_ident(a))
            .or_else(|| crate::text::pascal_case(label))
            .unwrap_or_else(|| fallback.to_string());
        let base = if base.starts_with(|c: char| c.is_ascii_lowercase()) {
            let mut c = base.chars();
            let f = c.next().unwrap().to_ascii_uppercase();
            std::iter::once(f).chain(c).collect()
        } else {
            base
        };
        self.fresh(&base)
    }

    /// An identifier for enum variant `label` of type `owner`, at `index`.
    pub fn variant_ident(&mut self, label: &str, alias: Option<&str>, owner: &str, index: usize) -> String {
        let direct = alias.map(|a| a.replace('-', "_")).filter(|a| is_ident(a)).or_else(|| {
            let l = label.trim();
            if is_ident(l) {
                Some(l.to_string())
            } else {
                crate::text::pascal_case(l)
                    .filter(|_| {
                        // Only when the label is mostly ASCII words.
                        l.is_ascii()
                    })
                    .filter(|p| is_ident(p))
            }
        });
        match direct {
            Some(d) if !self.is_used(&d) => {
                self.reserve(&d);
                d
            }
            Some(d) => self.fresh(&format!("{owner}_{d}")),
            None => self.fresh(&format!("{owner}_{}", index + 1)),
        }
    }
}

/// A local (non-global) name: `snake_case` of the alias or label, or `fallback`.
pub fn local_ident(label: &str, alias: Option<&str>, fallback: &str, taken: &mut HashSet<String>) -> String {
    let base = alias
        .and_then(crate::text::snake_case)
        .or_else(|| if label.is_ascii() { crate::text::snake_case(label) } else { None })
        .unwrap_or_else(|| fallback.to_string());
    let base = if is_ident(&base) { base } else { format!("{base}_") };
    if taken.insert(base.clone()) {
        return base;
    }
    for n in 2.. {
        let c = format!("{base}{n}");
        if taken.insert(c.clone()) {
            return c;
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases() {
        assert_eq!(split_alias("無料 (Free)"), ("無料".into(), Some("Free".into())));
        assert_eq!(split_alias("金額（amount: Cents）"), ("金額".into(), Some("amount".into())));
        assert_eq!(split_alias("金額 (円)"), ("金額 (円)".into(), None));
        assert_eq!(annotation_type("金額 (amount: Cents)").as_deref(), Some("Cents"));
    }

    #[test]
    fn registry() {
        let mut ids = Idents::default();
        assert_eq!(ids.type_ident("order status", None, "T1"), "OrderStatus");
        assert_eq!(ids.type_ident("注文状態", None, "OrderState"), "OrderState");
        assert_eq!(ids.variant_ident("Free", None, "Plan", 0), "Free");
        assert_eq!(ids.variant_ident("Free", None, "Tier", 0), "Tier_Free");
        assert_eq!(ids.variant_ident("下書き", None, "OrderState", 0), "OrderState_1");
        assert_eq!(ids.variant_ident("下書き", Some("Draft"), "S", 0), "Draft");
        assert!(!is_ident("match"));
    }
}
