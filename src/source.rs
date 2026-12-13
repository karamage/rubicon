//! A Markdown source file with a line index, so every extracted fact and every
//! diagnostic can point back at `path:line:col`.

use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug)]
pub struct SourceFile {
    /// The path as the user typed it (diagnostics stay clickable from the shell).
    pub path: String,
    pub text: String,
    line_starts: Vec<usize>,
}

impl SourceFile {
    pub fn new(path: impl Into<String>, text: impl Into<String>) -> Self {
        let mut text: String = text.into();
        // Normalize CRLF so byte offsets, hashes and line numbers agree on every OS.
        if text.contains('\r') {
            text = text.replace("\r\n", "\n").replace('\r', "\n");
        }
        let mut line_starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        SourceFile {
            path: path.into(),
            text,
            line_starts,
        }
    }

    pub fn line_count(&self) -> usize {
        if self.text.ends_with('\n') {
            self.line_starts.len() - 1
        } else {
            self.line_starts.len()
        }
    }

    /// 1-based line containing the byte `offset`.
    pub fn line_of(&self, offset: usize) -> usize {
        match self.line_starts.binary_search(&offset) {
            Ok(i) => i + 1,
            Err(i) => i,
        }
    }

    /// Byte offset where 1-based `line` starts.
    pub fn line_start(&self, line: usize) -> usize {
        self.line_starts.get(line.saturating_sub(1)).copied().unwrap_or(self.text.len())
    }

    /// Text of 1-based `line` without its newline.
    pub fn line_text(&self, line: usize) -> &str {
        if line == 0 || line > self.line_starts.len() {
            return "";
        }
        let start = self.line_starts[line - 1];
        let end = self.line_starts.get(line).map(|e| e - 1).unwrap_or(self.text.len());
        &self.text[start..end.max(start)]
    }

    /// 1-based character column of byte `offset` within its line.
    pub fn col_of(&self, offset: usize) -> usize {
        let line = self.line_of(offset);
        let start = self.line_start(line);
        let offset = offset.min(self.text.len());
        if offset < start {
            return 1;
        }
        self.text[start..offset].chars().count() + 1
    }

    /// Find `needle` on `line` and return its 1-based character column range
    /// (start, end-exclusive). The first occurrence at or after `from_col` wins.
    pub fn find_on_line(&self, line: usize, needle: &str, from_col: usize) -> Option<(usize, usize)> {
        if needle.is_empty() {
            return None;
        }
        let text = self.line_text(line);
        let skip: usize = text.chars().take(from_col.saturating_sub(1)).map(char::len_utf8).sum();
        let found = text[skip..].find(needle)? + skip;
        let col = text[..found].chars().count() + 1;
        Some((col, col + needle.chars().count()))
    }

    /// Display width of the first `col - 1` characters of `line` (for carets
    /// under East Asian wide characters).
    pub fn display_width_before(&self, line: usize, col: usize) -> usize {
        let text = self.line_text(line);
        let prefix: String = text.chars().take(col.saturating_sub(1)).collect();
        UnicodeWidthStr::width(prefix.as_str())
    }

    pub fn display_width_between(&self, line: usize, col: usize, end_col: usize) -> usize {
        let text = self.line_text(line);
        let seg: String = text.chars().skip(col.saturating_sub(1)).take(end_col.saturating_sub(col)).collect();
        UnicodeWidthStr::width(seg.as_str()).max(1)
    }

    pub fn sha256(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(self.text.as_bytes());
        let d = h.finalize();
        d.iter().map(|b| format!("{b:02x}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_columns() {
        let s = SourceFile::new("a.md", "ab\nあいう\r\nxyz");
        assert_eq!(s.line_count(), 3);
        assert_eq!(s.line_text(2), "あいう");
        assert_eq!(s.line_of(0), 1);
        assert_eq!(s.line_of(3), 2);
        let off = s.text.find('う').unwrap();
        assert_eq!(s.col_of(off), 3);
        assert_eq!(s.find_on_line(2, "いう", 1), Some((2, 4)));
        assert_eq!(s.display_width_before(2, 3), 4);
    }
}
