//! `.rubiconignore` parsing and fnmatch-style glob matching.
//!
//! Follows `.gitignore` / `.qedignore` conventions:
//! - One pattern per line
//! - `#` starts a comment; blank lines are ignored
//! - Glob syntax: `*` (any sequence), `?` (any single non-`/` char),
//!   `[abc]` (character class), `[!abc]` (negated class), `[a-z]` (range)
//! - Prefix `!` negates (un-ignores) a pattern — last matching pattern wins

use std::path::Path;

pub const IGNORE_FILE: &str = ".rubiconignore";

/// Match a single character against a bracket expression like `[abc]`,
/// `[!abc]`, or `[a-z]`. Returns `(matched, rest_after_closing_bracket)`.
fn match_bracket(pat: &[char], ch: char) -> Option<(bool, &[char])> {
    let (negate, mut rest) = match pat.first() {
        Some('!') => (true, &pat[1..]),
        _ => (false, pat),
    };
    let mut matched = false;
    while !rest.is_empty() {
        match rest {
            [']', tail @ ..] => {
                let res = if negate { !matched } else { matched };
                return Some((res, tail));
            }
            [low, '-', ']', tail @ ..] => {
                let hit = ch == *low || ch == '-';
                let res = if negate { !(matched || hit) } else { matched || hit };
                return Some((res, tail));
            }
            [low, '-', high, tail @ ..] => {
                if *low <= ch && ch <= *high {
                    matched = true;
                }
                rest = tail;
            }
            [c, tail @ ..] => {
                if *c == ch {
                    matched = true;
                }
                rest = tail;
            }
            [] => break,
        }
    }
    None
}

/// Match `name` against an fnmatch-style glob `pattern`.
///
/// Uses an iterative two-pointer backtracking algorithm with O(p × n) worst-case
/// time and O(1) extra stack space (immune to exponential backtracking).
pub fn fnmatch(pattern: &str, name: &str) -> bool {
    let pat: Vec<char> = pattern.chars().collect();
    let txt: Vec<char> = name.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti: usize = 0;

    while ti < txt.len() {
        if pi < pat.len() {
            match pat[pi] {
                '*' => {
                    star_pi = Some(pi + 1);
                    star_ti = ti;
                    pi += 1;
                    continue;
                }
                '?' if txt[ti] != '/' => {
                    pi += 1;
                    ti += 1;
                    continue;
                }
                '[' => {
                    if let Some((true, rem)) = match_bracket(&pat[pi + 1..], txt[ti]) {
                        pi = pat.len() - rem.len();
                        ti += 1;
                        continue;
                    }
                }
                c if c == txt[ti] => {
                    pi += 1;
                    ti += 1;
                    continue;
                }
                _ => {}
            }
        }
        if let Some(sp) = star_pi {
            star_ti += 1;
            ti = star_ti;
            pi = sp;
        } else {
            return false;
        }
    }

    while pi < pat.len() && pat[pi] == '*' {
        pi += 1;
    }
    pi == pat.len()
}

/// Parse `.rubiconignore` contents into ordered patterns.
pub fn parse_ignore_file(contents: &str) -> Vec<String> {
    contents
        .lines()
        .map(|l| l.trim_end().to_string())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// Read ignore patterns from `.rubiconignore` in `dir`, returning empty if absent.
pub fn read_ignore_patterns(dir: &Path) -> Vec<String> {
    let path = dir.join(IGNORE_FILE);
    match std::fs::read_to_string(path) {
        Ok(contents) => parse_ignore_file(&contents),
        Err(_) => Vec::new(),
    }
}

/// Return whether `name` (or relative path `rel_path`) should be ignored under
/// `patterns`. A leading `!` negates (un-ignores); last matching pattern wins.
///
/// If a pattern contains `/`, it is matched against `rel_path`; otherwise it
/// matches either the basename `name` or `rel_path`.
pub fn should_ignore_path(patterns: &[String], name: &str, rel_path: &str) -> bool {
    let mut ignored = false;
    let rel = rel_path.replace('\\', "/");
    let rel = rel.trim_start_matches("./");
    for raw in patterns {
        let (negated, pat) = match raw.strip_prefix('!') {
            Some(p) => (true, p),
            None => (false, raw.as_str()),
        };
        let pat = pat.trim_end_matches('/');
        let hit = if pat.contains('/') {
            fnmatch(pat, rel)
        } else {
            fnmatch(pat, name) || fnmatch(pat, rel)
        };
        if hit {
            ignored = !negated;
        }
    }
    ignored
}

/// Check if a single file/directory name is explicitly matched by a negation
/// (`!pattern`) rule in `patterns`.
pub fn is_explicitly_unignored(patterns: &[String], name: &str, rel_path: &str) -> bool {
    let rel = rel_path.replace('\\', "/");
    let rel = rel.trim_start_matches("./");
    let mut explicitly_allowed = false;
    for raw in patterns {
        let (negated, pat) = match raw.strip_prefix('!') {
            Some(p) => (true, p),
            None => (false, raw.as_str()),
        };
        let pat = pat.trim_end_matches('/');
        let hit = if pat.contains('/') {
            fnmatch(pat, rel)
        } else {
            fnmatch(pat, name) || fnmatch(pat, rel)
        };
        if hit {
            explicitly_allowed = negated;
        }
    }
    explicitly_allowed
}

/// Convenience wrapper for matching a single basename against `patterns`.
pub fn should_ignore(patterns: &[String], name: &str) -> bool {
    should_ignore_path(patterns, name, name)
}

/// Whether a contract-lock glob pattern contains only safe path/glob characters.
/// Rejects empty strings and shell metacharacters (`$`, `` ` ``, `;`, `&`, `|`, etc.).
pub fn is_valid_lock_glob(pattern: &str) -> bool {
    !pattern.is_empty()
        && pattern
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '*' | '?' | '/' | '.' | '_' | '-' | '[' | ']'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnmatch_wildcards_and_classes() {
        assert!(fnmatch("*.draft.md", "checkout.draft.md"));
        assert!(!fnmatch("*.draft.md", "checkout.md"));
        assert!(fnmatch("spec-?.md", "spec-1.md"));
        assert!(!fnmatch("spec-?.md", "spec-12.md"));
        assert!(!fnmatch("a?b", "a/b"));
        assert!(fnmatch("v[0-9].md", "v3.md"));
        assert!(!fnmatch("v[0-9].md", "va.md"));
        assert!(fnmatch("v[!0-9].md", "va.md"));
        assert!(!fnmatch("v[!0-9].md", "v3.md"));
        assert!(fnmatch("spec[abc].md", "specb.md"));
        assert!(fnmatch("a*b*c", "axxxbyyyc"));
    }

    #[test]
    fn ignore_file_negation_last_match_wins() {
        let contents = r#"
# Exclude scratch and draft specs
archive
wip/
*.draft.md
!important.draft.md
docs/tmp/*
"#;
        let pats = parse_ignore_file(contents);
        assert!(should_ignore(&pats, "archive"));
        assert!(should_ignore(&pats, "wip"));
        assert!(should_ignore(&pats, "foo.draft.md"));
        assert!(!should_ignore(&pats, "important.draft.md"));
        assert!(should_ignore_path(&pats, "x.md", "docs/tmp/x.md"));
        assert!(!should_ignore_path(&pats, "x.md", "docs/specs/x.md"));
    }

    #[test]
    fn negation_can_be_re_ignored() {
        let pats = parse_ignore_file("*.md\n!keep.md\nkeep.md\n");
        assert!(should_ignore(&pats, "keep.md"));
    }
}
