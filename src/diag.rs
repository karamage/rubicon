//! Diagnostics: one finding about the spec, anchored to `path:line:col`.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Note,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        }
    }
}

/// Output language for messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    En,
    Ja,
}

impl Lang {
    /// Pick the message for this language.
    pub fn t<'a>(self, en: &'a str, ja: &'a str) -> &'a str {
        match self {
            Lang::En => en,
            Lang::Ja => ja,
        }
    }

    pub fn parse(s: &str) -> Option<Lang> {
        match s.to_ascii_lowercase().as_str() {
            "en" | "english" => Some(Lang::En),
            "ja" | "jp" | "japanese" | "日本語" => Some(Lang::Ja),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Related {
    pub line: usize,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Diagnostic {
    pub code: &'static str,
    pub severity: Severity,
    pub message: String,
    /// The file the finding is in (set by the driver).
    pub file: String,
    pub line: usize,
    /// 1-based character column; 0 when the whole line is meant.
    pub col: usize,
    /// End column (exclusive); 0 when unknown.
    pub end_col: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<Related>,
    /// The requirement the finding belongs to, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
}

impl Diagnostic {
    pub fn new(code: &'static str, severity: Severity, line: usize, message: impl Into<String>) -> Self {
        Diagnostic {
            code,
            severity,
            message: message.into(),
            file: String::new(),
            line,
            col: 0,
            end_col: 0,
            label: None,
            help: None,
            notes: Vec::new(),
            related: Vec::new(),
            requirement: None,
        }
    }

    pub fn error(code: &'static str, line: usize, message: impl Into<String>) -> Self {
        Self::new(code, Severity::Error, line, message)
    }

    pub fn warning(code: &'static str, line: usize, message: impl Into<String>) -> Self {
        Self::new(code, Severity::Warning, line, message)
    }

    pub fn note(code: &'static str, line: usize, message: impl Into<String>) -> Self {
        Self::new(code, Severity::Note, line, message)
    }

    pub fn cols(mut self, col: usize, end_col: usize) -> Self {
        self.col = col;
        self.end_col = end_col;
        self
    }

    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.label = Some(l.into());
        self
    }

    pub fn help(mut self, h: impl Into<String>) -> Self {
        self.help = Some(h.into());
        self
    }

    pub fn note_line(mut self, n: impl Into<String>) -> Self {
        self.notes.push(n.into());
        self
    }

    pub fn related(mut self, line: usize, m: impl Into<String>) -> Self {
        self.related.push(Related { line, message: m.into() });
        self
    }

    pub fn req(mut self, id: Option<&str>) -> Self {
        self.requirement = id.map(str::to_string);
        self
    }
}
