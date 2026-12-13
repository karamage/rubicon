//! Markdown → a small block model with source lines.
//!
//! pulldown-cmark does the CommonMark/GFM parsing; this module folds its event
//! stream into headings, paragraphs, (nested) list items, tables and code
//! blocks, keeping the 1-based source line of every block, table row and list
//! item so later stages can report `spec.md:LINE`.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::ops::Range;

use crate::source::SourceFile;

#[derive(Clone, Debug, Default)]
pub struct Span {
    pub text: String,
    pub code: bool,
    pub strong: bool,
    pub emph: bool,
    pub link: Option<String>,
}

/// A run of inline content (a paragraph, a heading, a list item's text, a cell).
#[derive(Clone, Debug, Default)]
pub struct Inlines {
    pub spans: Vec<Span>,
    pub line: usize,
    pub end_line: usize,
}

impl Inlines {
    /// Text with code spans inlined verbatim (no backticks).
    pub fn plain(&self) -> String {
        let mut s = String::new();
        for sp in &self.spans {
            s.push_str(&sp.text);
        }
        s
    }

    /// Text with code spans wrapped in backticks, as written.
    pub fn display(&self) -> String {
        let mut s = String::new();
        for sp in &self.spans {
            if sp.code {
                s.push('`');
                s.push_str(&sp.text);
                s.push('`');
            } else {
                s.push_str(&sp.text);
            }
        }
        s
    }

    pub fn is_empty(&self) -> bool {
        self.spans.iter().all(|s| s.text.trim().is_empty())
    }

    pub fn codes(&self) -> Vec<&str> {
        self.spans.iter().filter(|s| s.code).map(|s| s.text.as_str()).collect()
    }

    pub fn links(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for s in &self.spans {
            if let Some(l) = s.link.as_deref() {
                if out.last() != Some(&l) {
                    out.push(l);
                }
            }
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub text: Inlines,
    pub children: Vec<Block>,
    pub line: usize,
    pub task: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub cells: Vec<Inlines>,
    pub line: usize,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub header: Row,
    pub rows: Vec<Row>,
    pub line: usize,
}

#[derive(Clone, Debug)]
pub enum Block {
    Heading {
        level: u8,
        text: Inlines,
        id: Option<String>,
    },
    Paragraph(Inlines),
    List {
        items: Vec<Item>,
        ordered: bool,
    },
    Table(Table),
    Code {
        lang: String,
        text: String,
        /// Line of the opening fence (or first line of an indented block).
        line: usize,
        /// Line of the first content line.
        body_line: usize,
    },
    Html {
        text: String,
        line: usize,
    },
}

impl Block {
    pub fn line(&self) -> usize {
        match self {
            Block::Heading { text, .. } => text.line,
            Block::Paragraph(p) => p.line,
            Block::List { items, .. } => items.first().map(|i| i.line).unwrap_or(0),
            Block::Table(t) => t.line,
            Block::Code { line, .. } => *line,
            Block::Html { line, .. } => *line,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Document {
    pub blocks: Vec<Block>,
    /// Every HTML comment `(line, text)`, used for `rubicon-disable` directives.
    pub comments: Vec<(usize, String)>,
}

struct Builder<'a, 's> {
    ev: Vec<(Event<'a>, Range<usize>)>,
    i: usize,
    src: &'s SourceFile,
    comments: Vec<(usize, String)>,
}

fn level_num(l: HeadingLevel) -> u8 {
    match l {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn is_placeholder_tag(h: &str) -> bool {
    let Some(inner) = h.strip_prefix('<').and_then(|s| s.strip_suffix('>')) else {
        return false;
    };
    if inner.is_empty() || inner.contains(|c: char| c.is_whitespace() || matches!(c, '/' | '=' | '"' | '\'' | '<' | '>')) {
        return false;
    }
    !matches!(
        inner.to_ascii_lowercase().as_str(),
        "a" | "b"
            | "br"
            | "code"
            | "del"
            | "details"
            | "div"
            | "em"
            | "hr"
            | "i"
            | "img"
            | "ins"
            | "kbd"
            | "mark"
            | "p"
            | "pre"
            | "s"
            | "small"
            | "span"
            | "strong"
            | "sub"
            | "summary"
            | "sup"
            | "u"
    )
}

fn is_inline(e: &Event) -> bool {
    match e {
        Event::Text(_)
        | Event::Code(_)
        | Event::SoftBreak
        | Event::HardBreak
        | Event::InlineHtml(_)
        | Event::FootnoteReference(_)
        | Event::TaskListMarker(_)
        | Event::InlineMath(_) => true,
        Event::Start(t) => matches!(
            t,
            Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. } | Tag::Superscript | Tag::Subscript
        ),
        Event::End(t) => matches!(
            t,
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image | TagEnd::Superscript | TagEnd::Subscript
        ),
        _ => false,
    }
}

impl<'a, 's> Builder<'a, 's> {
    fn line(&self, offset: usize) -> usize {
        self.src.line_of(offset)
    }

    fn end_line(&self, r: &Range<usize>) -> usize {
        self.src.line_of(r.end.saturating_sub(1).max(r.start))
    }

    /// Collect inline events. Stops before the first non-inline event, or
    /// consumes and stops at `End(end)` when given.
    fn inlines(&mut self, end: Option<TagEnd>, line: usize) -> (Inlines, Option<bool>) {
        let mut out = Inlines {
            spans: Vec::new(),
            line,
            end_line: line,
        };
        let mut strong = 0u32;
        let mut emph = 0u32;
        let mut link: Vec<String> = Vec::new();
        let mut task = None;
        while self.i < self.ev.len() {
            let (e, r) = self.ev[self.i].clone();
            if let (Some(end), Event::End(t)) = (end, &e) {
                if *t == end {
                    out.end_line = out.end_line.max(self.end_line(&r));
                    self.i += 1;
                    break;
                }
            }
            if end.is_none() && !is_inline(&e) {
                break;
            }
            self.i += 1;
            out.end_line = out.end_line.max(self.end_line(&r));
            let mut push = |text: String, code: bool| {
                out.spans.push(Span {
                    text,
                    code,
                    strong: strong > 0,
                    emph: emph > 0,
                    link: link.last().cloned(),
                });
            };
            match e {
                Event::Text(t) => push(t.to_string(), false),
                Event::Code(t) => push(t.to_string(), true),
                Event::InlineMath(t) => push(t.to_string(), true),
                Event::SoftBreak => push("\n".to_string(), false),
                Event::HardBreak => push("\n".to_string(), false),
                Event::InlineHtml(h) => {
                    let h = h.to_string();
                    if h.trim_start().starts_with("<!--") {
                        self.comments.push((self.line(r.start), h));
                    } else if is_placeholder_tag(&h) {
                        // CommonMark parses Gherkin placeholders like `<plan>` as raw HTML tags.
                        push(h, false);
                    }
                }
                Event::TaskListMarker(done) => task = Some(done),
                Event::Start(Tag::Strong) => strong += 1,
                Event::End(TagEnd::Strong) => strong = strong.saturating_sub(1),
                Event::Start(Tag::Emphasis) => emph += 1,
                Event::End(TagEnd::Emphasis) => emph = emph.saturating_sub(1),
                Event::Start(Tag::Link { dest_url, .. }) => link.push(dest_url.to_string()),
                Event::End(TagEnd::Link) => {
                    link.pop();
                }
                _ => {}
            }
        }
        (out, task)
    }

    fn blocks_until(&mut self, stop: TagEnd) -> Vec<Block> {
        let mut out = Vec::new();
        while self.i < self.ev.len() {
            if let Event::End(t) = &self.ev[self.i].0 {
                if *t == stop {
                    self.i += 1;
                    return out;
                }
            }
            self.block(&mut out);
        }
        out
    }

    /// Parse one block at the cursor and append it (block quotes and footnote
    /// definitions are flattened into their contents).
    fn block(&mut self, out: &mut Vec<Block>) {
        let (e, r) = self.ev[self.i].clone();
        let line = self.line(r.start);
        match e {
            Event::Start(Tag::Heading { level, id, .. }) => {
                self.i += 1;
                let (text, _) = self.inlines(Some(TagEnd::Heading(level)), line);
                out.push(Block::Heading {
                    level: level_num(level),
                    text,
                    id: id.map(|s| s.to_string()),
                });
            }
            Event::Start(Tag::Paragraph) => {
                self.i += 1;
                let (text, _) = self.inlines(Some(TagEnd::Paragraph), line);
                out.push(Block::Paragraph(text));
            }
            Event::Start(Tag::List(first)) => {
                self.i += 1;
                let mut items = Vec::new();
                while self.i < self.ev.len() {
                    match &self.ev[self.i].0 {
                        Event::End(TagEnd::List(_)) => {
                            self.i += 1;
                            break;
                        }
                        Event::Start(Tag::Item) => {
                            let iline = self.line(self.ev[self.i].1.start);
                            self.i += 1;
                            items.push(self.item(iline));
                        }
                        _ => self.i += 1,
                    }
                }
                out.push(Block::List {
                    items,
                    ordered: first.is_some(),
                });
            }
            Event::Start(Tag::Table(_)) => {
                self.i += 1;
                out.push(Block::Table(self.table(line)));
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                self.i += 1;
                let (lang, body_line) = match &kind {
                    CodeBlockKind::Fenced(l) => (l.trim().to_string(), line + 1),
                    CodeBlockKind::Indented => (String::new(), line),
                };
                let mut text = String::new();
                while self.i < self.ev.len() {
                    match &self.ev[self.i].0 {
                        Event::End(TagEnd::CodeBlock) => {
                            self.i += 1;
                            break;
                        }
                        Event::Text(t) => {
                            text.push_str(t);
                            self.i += 1;
                        }
                        _ => self.i += 1,
                    }
                }
                out.push(Block::Code { lang, text, line, body_line });
            }
            Event::Start(Tag::HtmlBlock) => {
                self.i += 1;
                let mut text = String::new();
                while self.i < self.ev.len() {
                    match &self.ev[self.i].0 {
                        Event::End(TagEnd::HtmlBlock) => {
                            self.i += 1;
                            break;
                        }
                        Event::Html(t) | Event::Text(t) => {
                            text.push_str(t);
                            self.i += 1;
                        }
                        _ => self.i += 1,
                    }
                }
                self.collect_comments(&text, line);
                out.push(Block::Html { text, line });
            }
            Event::Html(t) => {
                self.i += 1;
                let text = t.to_string();
                self.collect_comments(&text, line);
                out.push(Block::Html { text, line });
            }
            Event::Start(Tag::BlockQuote(_)) => {
                self.i += 1;
                let inner = self.blocks_until(TagEnd::BlockQuote(None));
                out.extend(inner);
            }
            Event::Start(Tag::FootnoteDefinition(_)) => {
                self.i += 1;
                let inner = self.blocks_until(TagEnd::FootnoteDefinition);
                out.extend(inner);
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                // Block quotes with a kind (`> [!NOTE]`) end with that kind.
                self.i += 1;
            }
            e if is_inline(&e) => {
                // Stray inline content at block level: treat as a paragraph.
                let (text, _) = self.inlines(None, line);
                if !text.is_empty() {
                    out.push(Block::Paragraph(text));
                }
            }
            _ => self.i += 1,
        }
    }

    fn collect_comments(&mut self, text: &str, line: usize) {
        let mut rest = text;
        let mut base_line = line;
        while let Some(start) = rest.find("<!--") {
            base_line += rest[..start].matches('\n').count();
            let after = &rest[start..];
            let end = after.find("-->").map(|e| e + 3).unwrap_or(after.len());
            self.comments.push((base_line, after[..end].to_string()));
            base_line += after[..end].matches('\n').count();
            rest = &after[end..];
        }
    }

    fn item(&mut self, line: usize) -> Item {
        let mut item = Item {
            text: Inlines {
                spans: Vec::new(),
                line,
                end_line: line,
            },
            children: Vec::new(),
            line,
            task: None,
        };
        let mut have_text = false;
        while self.i < self.ev.len() {
            let (e, r) = self.ev[self.i].clone();
            match e {
                Event::End(TagEnd::Item) => {
                    self.i += 1;
                    break;
                }
                ref ev if is_inline(ev) => {
                    let l = self.line(r.start);
                    let (text, task) = self.inlines(None, l);
                    if task.is_some() {
                        item.task = task;
                    }
                    if !have_text {
                        item.text = text;
                        have_text = true;
                    } else if !text.is_empty() {
                        item.children.push(Block::Paragraph(text));
                    }
                }
                _ => {
                    let mut tmp = Vec::new();
                    self.block(&mut tmp);
                    for b in tmp {
                        match b {
                            Block::Paragraph(p) if !have_text => {
                                item.text = p;
                                have_text = true;
                            }
                            other => item.children.push(other),
                        }
                    }
                }
            }
        }
        item
    }

    fn row(&mut self, end: TagEnd, line: usize) -> Row {
        let mut cells = Vec::new();
        while self.i < self.ev.len() {
            let (e, r) = self.ev[self.i].clone();
            match e {
                Event::End(t) if t == end => {
                    self.i += 1;
                    break;
                }
                Event::Start(Tag::TableCell) => {
                    self.i += 1;
                    let (c, _) = self.inlines(Some(TagEnd::TableCell), self.line(r.start));
                    cells.push(c);
                }
                _ => self.i += 1,
            }
        }
        Row { cells, line }
    }

    fn table(&mut self, line: usize) -> Table {
        let mut header = Row { cells: Vec::new(), line };
        let mut rows = Vec::new();
        while self.i < self.ev.len() {
            let (e, r) = self.ev[self.i].clone();
            match e {
                Event::End(TagEnd::Table) => {
                    self.i += 1;
                    break;
                }
                Event::Start(Tag::TableHead) => {
                    self.i += 1;
                    header = self.row(TagEnd::TableHead, self.line(r.start));
                }
                Event::Start(Tag::TableRow) => {
                    self.i += 1;
                    let l = self.line(r.start);
                    rows.push(self.row(TagEnd::TableRow, l));
                }
                _ => self.i += 1,
            }
        }
        Table { header, rows, line }
    }
}

/// Parse `src`, skipping the first `skip` bytes (front matter). Offsets stay
/// aligned with the original text because the skipped region is blanked out.
pub fn parse(src: &SourceFile, skip: usize) -> Document {
    let mut text = src.text.clone();
    if skip > 0 && skip <= src.text.len() {
        // Keep the byte length identical: every non-newline byte becomes a space.
        let bytes: Vec<u8> = src.text.as_bytes()[..skip].iter().map(|&x| if x == b'\n' { b'\n' } else { b' ' }).collect();
        text = String::from_utf8(bytes).unwrap_or_default() + &src.text[skip..];
    }
    let opts =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_FOOTNOTES | Options::ENABLE_HEADING_ATTRIBUTES;
    let ev: Vec<(Event, Range<usize>)> = Parser::new_ext(&text, opts).into_offset_iter().collect();
    // The events borrow `text`; convert to owned strings via 'static CowStr.
    let ev: Vec<(Event<'static>, Range<usize>)> = ev.into_iter().map(|(e, r)| (e.into_static(), r)).collect();
    let mut b = Builder {
        ev,
        i: 0,
        src,
        comments: Vec::new(),
    };
    let mut blocks = Vec::new();
    while b.i < b.ev.len() {
        b.block(&mut blocks);
    }
    Document { blocks, comments: b.comments }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(s: &str) -> Document {
        let src = SourceFile::new("t.md", s);
        parse(&src, 0)
    }

    #[test]
    fn headings_lists_tables() {
        let d = doc("# T\n\n- **A-1** text `code`\n  - child\n\n| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n");
        assert!(matches!(&d.blocks[0], Block::Heading { level: 1, .. }));
        match &d.blocks[1] {
            Block::List { items, .. } => {
                assert_eq!(items[0].text.plain(), "A-1 text code");
                assert_eq!(items[0].text.display(), "A-1 text `code`");
                assert!(items[0].text.spans[0].strong);
                assert_eq!(items[0].children.len(), 1);
            }
            b => panic!("{b:?}"),
        }
        match &d.blocks[2] {
            Block::Table(t) => {
                assert_eq!(t.header.cells.len(), 2);
                assert_eq!(t.rows.len(), 2);
                assert_eq!(t.rows[1].line, 9);
            }
            b => panic!("{b:?}"),
        }
    }

    #[test]
    fn code_blocks_and_comments() {
        let d = doc("<!-- rubicon-disable RB0301 -->\n\n```meta\nfile \"a\" exists\n```\n");
        assert_eq!(d.comments.len(), 1);
        assert_eq!(d.comments[0].0, 1);
        match &d.blocks[1] {
            Block::Code { lang, body_line, text, .. } => {
                assert_eq!(lang, "meta");
                assert_eq!(*body_line, 4);
                assert_eq!(text, "file \"a\" exists\n");
            }
            b => panic!("{b:?}"),
        }
    }

    #[test]
    fn front_matter_offsets_preserved() {
        let s = "---\nspec: x\n---\n# H\n";
        let src = SourceFile::new("t.md", s);
        let d = parse(&src, 16);
        assert_eq!(d.blocks[0].line(), 4);
    }
}
