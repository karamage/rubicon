//! A strict, dependency-free subset of YAML for spec front matter:
//! `key: scalar`, `key: [a, b]` and block lists (`key:` then `  - a`).
//! Anything else is reported instead of being guessed.

use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum FmValue {
    Str(String),
    List(Vec<String>),
}

impl FmValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            FmValue::Str(s) => Some(s),
            FmValue::List(_) => None,
        }
    }

    pub fn as_list(&self) -> Vec<String> {
        match self {
            FmValue::Str(s) if s.is_empty() => Vec::new(),
            FmValue::Str(s) => vec![s.clone()],
            FmValue::List(v) => v.clone(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FrontMatter {
    pub entries: BTreeMap<String, (FmValue, usize)>,
    /// Byte length of the front matter including both `---` fences.
    pub len: usize,
    /// (line, message) for lines that are not in the supported subset.
    pub errors: Vec<(usize, String)>,
}

impl FrontMatter {
    pub fn get(&self, key: &str) -> Option<&FmValue> {
        self.entries.get(key).map(|(v, _)| v)
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(FmValue::as_str)
    }

    pub fn list(&self, key: &str) -> Vec<String> {
        self.get(key).map(FmValue::as_list).unwrap_or_default()
    }

    pub fn line(&self, key: &str) -> Option<usize> {
        self.entries.get(key).map(|(_, l)| *l)
    }
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\''))) {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

fn strip_comment(s: &str) -> &str {
    // A ` #` outside quotes starts a comment.
    let mut in_q: Option<char> = None;
    let bytes: Vec<char> = s.chars().collect();
    let mut byte = 0usize;
    for (i, c) in bytes.iter().enumerate() {
        match (in_q, *c) {
            (None, '"') | (None, '\'') => in_q = Some(*c),
            (Some(q), c2) if c2 == q => in_q = None,
            (None, '#') if i == 0 || bytes[i - 1].is_whitespace() => return &s[..byte],
            _ => {}
        }
        byte += c.len_utf8();
    }
    s
}

fn split_flow_list(s: &str) -> Vec<String> {
    let inner = s.trim().trim_start_matches('[').trim_end_matches(']');
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q: Option<char> = None;
    for c in inner.chars() {
        match (in_q, c) {
            (None, '"') | (None, '\'') => {
                in_q = Some(c);
                cur.push(c);
            }
            (Some(q), c2) if c2 == q => {
                in_q = None;
                cur.push(c);
            }
            (None, ',') => {
                if !cur.trim().is_empty() {
                    out.push(unquote(&cur));
                }
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(unquote(&cur));
    }
    out
}

/// Parse front matter at the very start of `text`. Returns `None` if the
/// document does not start with a `---` fence.
pub fn parse(text: &str) -> Option<FrontMatter> {
    let rest = text.strip_prefix("---\n")?;
    let mut fm = FrontMatter::default();
    let mut consumed = 4usize;
    let mut closed = false;
    let mut current_list: Option<(String, usize, Vec<String>)> = None;
    for (idx, raw) in rest.split_inclusive('\n').enumerate() {
        let line_no = idx + 2;
        consumed += raw.len();
        let line = raw.trim_end_matches('\n');
        if line == "---" || line == "..." {
            closed = true;
            break;
        }
        let body = strip_comment(line);
        if body.trim().is_empty() {
            continue;
        }
        let trimmed = body.trim_start();
        if let Some(item) = trimmed.strip_prefix("- ").or_else(|| (trimmed == "-").then_some("")) {
            if let Some((_, _, items)) = current_list.as_mut() {
                items.push(unquote(item));
            } else {
                fm.errors.push((line_no, "list item without a key above it".to_string()));
            }
            continue;
        }
        if let Some((k, l, items)) = current_list.take() {
            fm.entries.insert(k, (FmValue::List(items), l));
        }
        if body.starts_with(' ') || body.starts_with('\t') {
            fm.errors
                .push((line_no, "nested mappings are not supported; use `key: value` or a list".to_string()));
            continue;
        }
        match body.split_once(':') {
            Some((k, v)) => {
                let key = k.trim().to_string();
                let v = v.trim();
                if v.is_empty() {
                    current_list = Some((key, line_no, Vec::new()));
                } else if v.starts_with('[') {
                    fm.entries.insert(key, (FmValue::List(split_flow_list(v)), line_no));
                } else {
                    fm.entries.insert(key, (FmValue::Str(unquote(v)), line_no));
                }
            }
            None => fm.errors.push((line_no, format!("expected `key: value`, found `{}`", body.trim()))),
        }
    }
    if let Some((k, l, items)) = current_list.take() {
        fm.entries.insert(k, (FmValue::List(items), l));
    }
    if !closed {
        fm.errors.push((1, "front matter is not closed with `---`".to_string()));
    }
    fm.len = consumed.min(text.len());
    Some(fm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_subset() {
        let t = "---\nspec: checkout  # name\ntitle: \"決済: 仕様\"\nprotect: [\"tests/**\", a.json]\ndisable:\n  - RB0301\n  - RB0302\n---\n# Body\n";
        let fm = parse(t).unwrap();
        assert!(fm.errors.is_empty(), "{:?}", fm.errors);
        assert_eq!(fm.str("spec"), Some("checkout"));
        assert_eq!(fm.str("title"), Some("決済: 仕様"));
        assert_eq!(fm.list("protect"), vec!["tests/**", "a.json"]);
        assert_eq!(fm.list("disable"), vec!["RB0301", "RB0302"]);
        assert_eq!(&t[fm.len..], "# Body\n");
        assert_eq!(fm.line("disable"), Some(5));
    }

    #[test]
    fn reports_unclosed() {
        let fm = parse("---\nspec: x\n").unwrap();
        assert_eq!(fm.errors.len(), 1);
    }

    #[test]
    fn no_front_matter() {
        assert!(parse("# Title\n").is_none());
    }
}
