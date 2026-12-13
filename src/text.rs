//! Language-neutral text helpers: width/compatibility normalization, script
//! detection, sentence splitting and stem extraction for Japanese and English.

use unicode_normalization::UnicodeNormalization;

/// NFKC normalization: full-width ASCII becomes ASCII, half-width katakana
/// becomes full-width, `①` becomes `1`, and so on.
pub fn nfkc(s: &str) -> String {
    s.nfkc().collect()
}

pub fn is_hiragana(c: char) -> bool {
    ('\u{3041}'..='\u{309F}').contains(&c)
}

pub fn is_katakana(c: char) -> bool {
    ('\u{30A0}'..='\u{30FF}').contains(&c) || ('\u{31F0}'..='\u{31FF}').contains(&c)
}

pub fn is_kanji(c: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&c) || ('\u{3400}'..='\u{4DBF}').contains(&c) || c == '々'
}

pub fn is_cjk(c: char) -> bool {
    is_hiragana(c) || is_katakana(c) || is_kanji(c) || ('\u{3000}'..='\u{303F}').contains(&c)
}

/// True when most letters of `s` are Japanese.
pub fn looks_japanese(s: &str) -> bool {
    let mut cjk = 0usize;
    let mut latin = 0usize;
    for c in s.chars() {
        if is_hiragana(c) || is_katakana(c) || is_kanji(c) {
            cjk += 1;
        } else if c.is_ascii_alphabetic() {
            latin += 1;
        }
    }
    // Japanese packs roughly three times more meaning per character.
    cjk * 3 >= latin && cjk > 0
}

/// Split prose into sentences on `。！？!?` and on `. ` followed by an
/// uppercase letter. Returns `(byte_offset, sentence)` pairs.
pub fn sentences(s: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (pos, c) = chars[i];
        let end_here = match c {
            '。' | '！' | '？' => true,
            '!' | '?' => true,
            '.' => {
                // An English full stop: followed by whitespace then a capital/digit or end.
                let next = chars.get(i + 1).map(|x| x.1);
                let after = chars.get(i + 2).map(|x| x.1);
                match next {
                    None => true,
                    Some(n) if n.is_whitespace() => after.is_none_or(|a| a.is_uppercase() || !a.is_ascii()),
                    _ => false,
                }
            }
            '\n' => true,
            _ => false,
        };
        if end_here {
            let end = pos + c.len_utf8();
            let piece = &s[start..end];
            if !piece.trim().is_empty() {
                let lead = piece.len() - piece.trim_start().len();
                out.push((start + lead, piece.trim()));
            }
            start = end;
        }
        i += 1;
    }
    if start < s.len() {
        let piece = &s[start..];
        if !piece.trim().is_empty() {
            let lead = piece.len() - piece.trim_start().len();
            out.push((start + lead, piece.trim()));
        }
    }
    out
}

/// Strip sentence-final punctuation and whitespace.
pub fn trim_punct(s: &str) -> &str {
    s.trim().trim_end_matches(['。', '.', '！', '!', '？', '?', '、', ',', ' ', '　']).trim()
}

/// Remove the trailing run of hiragana: `出力しない` → `出力`, `扱わ` → `扱`.
/// Used to compare the predicate of two sentences across conjugations.
pub fn strip_trailing_hiragana(s: &str) -> &str {
    let mut end = s.len();
    for (i, c) in s.char_indices().rev() {
        if is_hiragana(c) {
            end = i;
        } else {
            break;
        }
    }
    if end == 0 {
        s
    } else {
        &s[..end]
    }
}

/// Collapse whitespace and drop markdown emphasis markers.
pub fn squash(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            if !last_space && !out.is_empty() {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(c);
            last_space = false;
        }
    }
    out.trim_end().to_string()
}

/// `PascalCase` from ASCII words; `None` if `s` has no ASCII letters.
pub fn pascal_case(s: &str) -> Option<String> {
    let mut out = String::new();
    for word in s.split(|c: char| !c.is_ascii_alphanumeric()) {
        if word.is_empty() {
            continue;
        }
        let mut cs = word.chars();
        if let Some(f) = cs.next() {
            out.push(f.to_ascii_uppercase());
            out.extend(cs);
        }
    }
    if out.is_empty() || !out.chars().any(|c| c.is_ascii_alphabetic()) {
        None
    } else {
        if out.starts_with(|c: char| c.is_ascii_digit()) {
            out.insert(0, 'N');
        }
        Some(out)
    }
}

/// `snake_case` from ASCII words; `None` if `s` has no ASCII letters.
pub fn snake_case(s: &str) -> Option<String> {
    let mut words: Vec<String> = Vec::new();
    for word in s.split(|c: char| !c.is_ascii_alphanumeric()) {
        if word.is_empty() {
            continue;
        }
        // Split camelCase boundaries.
        let mut cur = String::new();
        let mut prev_lower = false;
        for c in word.chars() {
            if c.is_ascii_uppercase() && prev_lower {
                words.push(cur.to_ascii_lowercase());
                cur = String::new();
            }
            prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
            cur.push(c);
        }
        if !cur.is_empty() {
            words.push(cur.to_ascii_lowercase());
        }
    }
    let out = words.join("_");
    if out.is_empty() || !out.chars().any(|c| c.is_ascii_alphabetic()) {
        None
    } else if out.starts_with(|c: char| c.is_ascii_digit()) {
        Some(format!("n_{out}"))
    } else {
        Some(out)
    }
}

/// GitHub-style heading anchor: lowercase, spaces to `-`, punctuation dropped
/// (Unicode letters and digits are kept, as GitHub does).
pub fn anchor(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars() {
        if c.is_alphanumeric() || c == '-' || c == '_' {
            out.extend(c.to_lowercase());
        } else if c == ' ' {
            out.push('-');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_japanese_and_english() {
        let s = "金額は整数とする。小数は使わない。 The API MUST log. It may retry.";
        let v: Vec<&str> = sentences(s).into_iter().map(|x| x.1).collect();
        assert_eq!(v, vec!["金額は整数とする。", "小数は使わない。", "The API MUST log.", "It may retry."]);
    }

    #[test]
    fn decimal_point_is_not_a_sentence_end() {
        let v = sentences("Timeout is 1.5 s. Done.");
        assert_eq!(v.len(), 2);
    }

    #[test]
    fn stems() {
        assert_eq!(strip_trailing_hiragana("ログを出力しない"), "ログを出力");
        assert_eq!(strip_trailing_hiragana("ログを出力する"), "ログを出力");
    }

    #[test]
    fn cases() {
        assert_eq!(pascal_case("order status").as_deref(), Some("OrderStatus"));
        assert_eq!(snake_case("orderStatus").as_deref(), Some("order_status"));
        assert_eq!(snake_case("料金"), None);
        assert_eq!(anchor("3.2 Fee rules (FEE)"), "32-fee-rules-fee");
    }

    #[test]
    fn detects_japanese() {
        assert!(looks_japanese("金額は整数で扱う。API を使う"));
        assert!(!looks_japanese("The system MUST respond"));
    }
}
