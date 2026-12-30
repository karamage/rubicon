//! Markdown block model → structured spec IR.
//!
//! Recognition is purely syntactic and deterministic: requirement ids at the
//! start of a heading, paragraph or list item; labeled clauses under them;
//! glossary and types sections; decision tables (an `→` column or a caption);
//! state transition tables and Mermaid `stateDiagram`s; numeric constraints in
//! normative sentences; Given/When/Then steps; and ```meta blocks. Everything
//! else stays prose and is only linted.

pub mod cells;
pub mod clauses;
pub mod constraint;
pub mod tables;

use regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

use crate::diag::{Diagnostic, Lang};
use crate::frontmatter::FrontMatter;
use crate::ir::*;
use crate::lexicon::{self, Strength};
use crate::markdown::{Block, Document, Inlines, Item, Table};
use crate::source::SourceFile;
use crate::text;
use clauses::ClauseKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionKind {
    Normal,
    Glossary,
    Types,
}

#[derive(Clone, Debug)]
pub struct RawTable {
    pub table: Table,
    pub caption: Option<String>,
    pub heading: Option<String>,
    pub section: Option<usize>,
    pub req: Option<String>,
    pub nested: bool,
    pub machine: bool,
}

#[derive(Clone, Debug)]
pub struct RawMermaid {
    pub text: String,
    pub body_line: usize,
    pub heading: Option<String>,
    pub section: Option<usize>,
    pub req: Option<String>,
    pub nested: bool,
}

/// One sentence of a requirement or of a normative statement, with its code
/// marks removed and soft line breaks joined.
#[derive(Clone, Debug)]
pub struct Sentence {
    pub text: String,
    pub line: usize,
    pub requirement: Option<String>,
    pub strength: Option<Strength>,
}

#[derive(Clone, Debug, Default)]
pub struct SectionDecl {
    pub initial: Option<(String, usize)>,
    pub terminal: Vec<(String, usize)>,
    pub first_match: bool,
    pub otherwise: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RawType {
    pub label: String,
    pub alias: Option<String>,
    pub values: String,
    pub line: usize,
}

/// Everything collected while walking the document, before tables are typed.
pub struct Walk<'a> {
    pub src: &'a SourceFile,
    pub lang: Lang,
    pub diags: Vec<Diagnostic>,
    pub sections: Vec<Section>,
    section_kinds: Vec<SectionKind>,
    section_stack: Vec<usize>,
    anchors: HashMap<String, usize>,
    pub glossary: Vec<Term>,
    pub raw_types: Vec<RawType>,
    pub requirements: Vec<Requirement>,
    pub statements: Vec<Statement>,
    pub constraints: Vec<Constraint>,
    pub backgrounds: Vec<Background>,
    pub scenarios: Vec<Scenario>,
    pub references: Vec<Reference>,
    pub embedded: Vec<Embedded>,
    pub raw_tables: Vec<RawTable>,
    pub raw_mermaid: Vec<RawMermaid>,
    pub decls: BTreeMap<usize, SectionDecl>,
    pub sentences: Vec<Sentence>,
    /// Requirements a table or state machine has been attached to.
    modeled: HashSet<usize>,
    heading_req: Option<(usize, u8)>,
    last_req: Option<usize>,
    pending_target: Option<usize>,
    caption: Option<(String, usize)>,
    current_scenario: Option<usize>,
    /// Active MDG `Rule:` heading (name, level, tags).
    mdg_rule: Option<(String, u8, Vec<String>)>,
    /// Active MDG `Background:` heading (index into `backgrounds`, level).
    mdg_background: Option<(usize, u8)>,
    /// Active MDG `Scenario:` / `Scenario Outline:` heading (scenario idx, level).
    mdg_scenario: Option<(usize, u8)>,
    /// Pending MDG `Examples:` heading waiting for the next GFM table:
    /// (scenario idx, optional name, heading line, tags).
    mdg_examples: Option<(usize, Option<String>, usize, Vec<String>)>,
    /// MDG feature-level tags from `# Feature: ...`.
    mdg_feature_tags: Vec<String>,
    /// Pending tags from a tag line (`@smoke` or `` `@smoke` ``) right before a heading.
    pending_tags: Vec<String>,
    type_heading: Option<(String, Option<String>, usize, u8)>,
    /// Lines where a requirement's body text came from (for lint positions).
    pub req_lines: HashMap<usize, Vec<usize>>,
}

fn id_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^[A-Z][A-Z0-9]*(?:[-_.][A-Za-z0-9]+)*$").unwrap())
}

fn bare_id_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^([A-Z][A-Z0-9]*(?:[-_.][A-Z0-9]+)*)(?:[\s:：.、)\]]|$)").unwrap())
}

pub fn ref_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\b([A-Z][A-Z0-9]*(?:[-_][A-Z0-9]+)*[-_]\d+[A-Za-z]?)\b").unwrap())
}

const NOT_IDS: &[&str] = &[
    "MUST",
    "SHALL",
    "SHOULD",
    "MAY",
    "NOT",
    "REQUIRED",
    "OPTIONAL",
    "RECOMMENDED",
    "NOTE",
    "NOTES",
    "TODO",
    "TBD",
    "FIXME",
    "XXX",
    "WARNING",
    "IMPORTANT",
    "TIP",
    "CAUTION",
    "INFO",
    "API",
    "URL",
    "URI",
    "HTTP",
    "HTTPS",
    "JSON",
    "YAML",
    "XML",
    "HTML",
    "CSS",
    "SQL",
    "ID",
    "UI",
    "UX",
    "OK",
    "NG",
    "AND",
    "OR",
    "IF",
    "THEN",
    "ELSE",
    "GIVEN",
    "WHEN",
    "FAQ",
    "PR",
    "CI",
    "CD",
    "DB",
];

/// Mask code spans so prose rules ignore code.
pub fn prose(display: &str) -> String {
    let mut out = String::with_capacity(display.len());
    let mut in_code = false;
    for c in display.chars() {
        if c == '`' {
            in_code = !in_code;
            out.push(' ');
        } else if in_code {
            out.push(if c.is_ascii() { 'x' } else { 'ｘ' });
        } else {
            out.push(c);
        }
    }
    out
}

fn classify_section(title: &str) -> SectionKind {
    let t = text::nfkc(title).to_lowercase();
    let t = t.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ' ' || c == '-' || c == '第' || c == '章' || c == '節');
    let t = t.trim();
    const G: &[&str] = &[
        "用語",
        "用語集",
        "用語定義",
        "用語の定義",
        "定義",
        "glossary",
        "definitions",
        "terminology",
        "terms",
        "vocabulary",
    ];
    const T: &[&str] = &[
        "型",
        "型定義",
        "データ型",
        "列挙型",
        "値の定義",
        "ドメイン",
        "types",
        "data types",
        "type definitions",
        "enums",
        "enumerations",
        "domains",
        "value types",
    ];
    if G.iter().any(|k| t.starts_with(k)) {
        SectionKind::Glossary
    } else if T.iter().any(|k| {
        t == *k
            || t.starts_with(&format!("{k} "))
            || t.starts_with(&format!("{k}("))
            || t.starts_with(&format!("{k}（"))
            || (k.chars().count() > 1 && t.starts_with(k))
    }) {
        SectionKind::Types
    } else {
        SectionKind::Normal
    }
}

impl<'a> Walk<'a> {
    fn new(src: &'a SourceFile, lang: Lang) -> Self {
        Walk {
            src,
            lang,
            diags: Vec::new(),
            sections: Vec::new(),
            section_kinds: Vec::new(),
            section_stack: Vec::new(),
            anchors: HashMap::new(),
            glossary: Vec::new(),
            raw_types: Vec::new(),
            requirements: Vec::new(),
            statements: Vec::new(),
            constraints: Vec::new(),
            backgrounds: Vec::new(),
            scenarios: Vec::new(),
            references: Vec::new(),
            embedded: Vec::new(),
            raw_tables: Vec::new(),
            raw_mermaid: Vec::new(),
            decls: BTreeMap::new(),
            sentences: Vec::new(),
            modeled: HashSet::new(),
            heading_req: None,
            last_req: None,
            pending_target: None,
            caption: None,
            current_scenario: None,
            mdg_rule: None,
            mdg_background: None,
            mdg_scenario: None,
            mdg_examples: None,
            mdg_feature_tags: Vec::new(),
            pending_tags: Vec::new(),
            type_heading: None,
            req_lines: HashMap::new(),
        }
    }

    fn section(&self) -> Option<usize> {
        self.section_stack.last().copied()
    }

    fn kind(&self) -> SectionKind {
        self.section().map(|s| self.section_kinds[s]).unwrap_or(SectionKind::Normal)
    }

    fn heading_text(&self) -> Option<String> {
        self.section().map(|s| self.sections[s].title.clone())
    }

    fn req_id(&self, idx: Option<usize>) -> Option<String> {
        idx.map(|i| self.requirements[i].id.clone())
    }

    /// The requirement a table or code block belongs to.
    fn scope(&self, parent: Option<usize>) -> Option<usize> {
        parent.or(self.heading_req.map(|(i, _)| i)).or(self.last_req)
    }

    /// The requirement a table or state machine defines, and whether it is
    /// nested under it. Below a list of requirements the one that points at the
    /// model (`these transitions`, `次の判定表`) owns it, not merely the last.
    fn model_scope(&mut self, parent: Option<usize>) -> (Option<usize>, bool) {
        let owner = match parent.or(self.heading_req.map(|(i, _)| i)) {
            Some(r) => (Some(r), true),
            None => {
                let mut found = None;
                if let Some(last) = self.last_req {
                    let section = self.requirements[last].section;
                    for i in (0..=last).rev() {
                        let r = &self.requirements[i];
                        if r.section != section || (i != last && self.modeled.contains(&i)) {
                            break;
                        }
                        // `Bind:` tests a model, so its requirement has one.
                        if refers_to_model(r) || !r.binds.is_empty() {
                            found = Some(i);
                            break;
                        }
                    }
                }
                (found.or(self.last_req), false)
            }
        };
        self.modeled.extend(owner.0);
        owner
    }

    fn collect_sentences(&mut self, display: &str, line: usize, req: Option<usize>) {
        let requirement = self.req_id(req);
        // Join soft breaks: a space, except between two Japanese characters.
        let mut chars: Vec<(char, usize)> = Vec::new();
        let mut at = line;
        let src: Vec<char> = display.chars().collect();
        for (i, &c) in src.iter().enumerate() {
            if c != '\n' {
                chars.push((c, at));
                continue;
            }
            let cjk = |c: Option<&char>| c.is_some_and(|c| text::is_cjk(*c));
            if !(cjk(i.checked_sub(1).and_then(|j| src.get(j))) && cjk(src.get(i + 1))) {
                chars.push((' ', at));
            }
            at += 1;
        }
        let joined: String = chars.iter().map(|x| x.0).collect();
        // `prose` keeps one char per char, so char offsets carry over.
        let masked = prose(&joined);
        for (off, s) in text::sentences(&masked) {
            let from = masked[..off].chars().count();
            let original: String = chars[from..from + s.chars().count()].iter().map(|x| x.0).filter(|c| *c != '`').collect();
            self.sentences.push(Sentence {
                text: text::squash(&original),
                line: chars[from].1,
                requirement: requirement.clone(),
                strength: lexicon::find_modals(s).first().map(|m| m.strength),
            });
        }
    }

    /// Detect a requirement id at the start of an inline run.
    /// Returns (id, rest-of-text-as-displayed).
    fn leading_id(&self, inl: &Inlines) -> Option<(String, String)> {
        let first = inl.spans.iter().find(|s| !s.text.trim().is_empty())?;
        let display = inl.display();
        let d = display.trim_start();
        let (cand, marked, rest) = if (first.strong || first.code) && {
            let t = first.text.trim().trim_end_matches([':', '：', '.']);
            id_re().is_match(t)
        } {
            let t = first.text.trim();
            let token = t.trim_end_matches([':', '：', '.']).to_string();
            let skip = if first.code {
                d.find('`').and_then(|a| d[a + 1..].find('`').map(|b| a + b + 2)).unwrap_or(0)
            } else {
                d.find(t).map(|p| p + t.len()).unwrap_or(0)
            };
            (token, true, d[skip..].to_string())
        } else if let Some(r) = d.strip_prefix('[') {
            let end = r.find(']')?;
            let token = r[..end].trim().to_string();
            if !id_re().is_match(&token) {
                return None;
            }
            (token, true, r[end + 1..].to_string())
        } else {
            let c = bare_id_re().captures(d)?;
            let token = c.get(1)?.as_str().to_string();
            let rest = d[token.len()..].to_string();
            (token, false, rest)
        };
        if cand.len() > 40 || NOT_IDS.contains(&cand.as_str()) {
            return None;
        }
        let has_digit = cand.chars().any(|c| c.is_ascii_digit());
        let rest = rest
            .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '：' | '.' | '-' | '–' | '—' | ')' | ']' | '、'))
            .to_string();
        if !has_digit {
            // A digit-less marked token (`**HYGIENE**`) is an id only when the
            // rest of the statement is normative.
            if !marked || lexicon::strength_of(&prose(&rest)).is_none() {
                return None;
            }
        }
        if !marked && !(cand.contains('-') || cand.contains('_')) {
            return None;
        }
        Some((cand, rest))
    }

    fn add_requirement(&mut self, id: String, rest: &str, line: usize, end_line: usize, heading: Option<u8>) -> usize {
        let p = prose(rest);
        let (strength, keyword) = match lexicon::strength_of(&p) {
            Some((s, m)) => (Some(s), Some(m.text)),
            None => (None, None),
        };
        let idx = self.requirements.len();
        let (title, text) = if heading.is_some() {
            (Some(text::squash(rest)).filter(|t| !t.is_empty()), String::new())
        } else {
            (None, text::squash(rest))
        };
        self.requirements.push(Requirement {
            id,
            title,
            text,
            strength,
            keyword,
            section: self.section(),
            line,
            end_line,
            rationale: Vec::new(),
            hints: Vec::new(),
            traces: Vec::new(),
            depends: Vec::new(),
            priority: None,
            binds: Vec::new(),
            schedule: None,
            skip: None,
            locks: Vec::new(),
            properties: Vec::new(),
            proofs: Vec::new(),
            reviews: Vec::new(),
            humans: Vec::new(),
            checks: Vec::new(),
            decisions: Vec::new(),
            machines: Vec::new(),
            constraints: Vec::new(),
            scenarios: Vec::new(),
            verification: Verification::None,
            heading_level: heading,
        });
        self.req_lines.entry(idx).or_default().push(line);
        self.current_scenario = None;
        self.collect_refs(rest, line, Some(idx));
        self.collect_constraints(rest, line, Some(idx));
        self.collect_sentences(rest, line, Some(idx));
        idx
    }

    /// Append body text to a requirement and recompute its strength if it had none.
    fn append_text(&mut self, idx: usize, display: &str, line: usize) {
        let t = text::squash(display);
        if t.is_empty() {
            return;
        }
        {
            let r = &mut self.requirements[idx];
            if r.text.is_empty() {
                r.text = t.clone();
            } else {
                r.text.push('\n');
                r.text.push_str(&t);
            }
            r.end_line = r.end_line.max(line);
            if r.strength.is_none() {
                if let Some((s, m)) = lexicon::strength_of(&prose(&t)) {
                    r.strength = Some(s);
                    r.keyword = Some(m.text);
                }
            }
        }
        self.req_lines.entry(idx).or_default().push(line);
        self.collect_refs(display, line, Some(idx));
        self.collect_constraints(display, line, Some(idx));
        self.collect_sentences(display, line, Some(idx));
    }

    fn collect_refs(&mut self, display: &str, line: usize, from: Option<usize>) {
        let from_id = self.req_id(from);
        let masked = prose(display);
        for c in ref_re().captures_iter(&masked) {
            let target = c.get(1).unwrap().as_str().to_string();
            if Some(&target) == from_id.as_ref() {
                continue;
            }
            self.references.push(Reference {
                from: from_id.clone(),
                target,
                kind: "requirement".to_string(),
                line,
                resolved: false,
            });
        }
    }

    fn collect_links(&mut self, inl: &Inlines, from: Option<usize>) {
        let from_id = self.req_id(from);
        for l in inl.links() {
            if let Some(a) = l.strip_prefix('#') {
                self.references.push(Reference {
                    from: from_id.clone(),
                    target: a.to_string(),
                    kind: "anchor".to_string(),
                    line: inl.line,
                    resolved: false,
                });
            }
        }
    }

    fn collect_constraints(&mut self, display: &str, line: usize, req: Option<usize>) {
        let p = prose(display);
        let rid = self.req_id(req);
        for (_, s) in text::sentences(&p) {
            let modals = lexicon::find_modals(s);
            if modals.is_empty() && req.is_none() {
                continue;
            }
            let neg = modals.first().map(|m| m.strength.is_negative()).unwrap_or(false);
            for c in constraint::extract(s, neg, line, rid.as_deref()) {
                let ci = self.constraints.len();
                self.constraints.push(c);
                if let Some(r) = req {
                    self.requirements[r].constraints.push(ci);
                }
            }
        }
    }

    fn statements_in(&mut self, display: &str, line: usize) {
        let p = prose(display);
        for (off, s) in text::sentences(&p) {
            if let Some(m) = lexicon::find_modals(s).into_iter().next() {
                // `prose` keeps one char per char, so the same char range of the
                // display text is the sentence with its code spans intact.
                let ci = p[..off].chars().count();
                let original: String = display.chars().skip(ci).take(s.chars().count()).collect();
                // Reading instructions (`詳細は…を参照すること`, `see …`) are not obligations.
                let before = &s[..m.start];
                if before.trim_end().ends_with("参照") || before.trim_end().ends_with("参照の") || s.contains("を参照") && m.text.starts_with('こ') {
                    continue;
                }
                // Lowercase English `must` in narrative text is still normative.
                self.statements.push(Statement {
                    text: text::squash(&original),
                    strength: m.strength,
                    keyword: m.text,
                    line,
                    section: self.section(),
                });
                self.collect_constraints(s, line, None);
            }
        }
    }

    fn heading(&mut self, level: u8, inl: &Inlines, id: &Option<String>) {
        let title = text::squash(&inl.plain());
        while let Some(&top) = self.section_stack.last() {
            if self.sections[top].level >= level {
                self.section_stack.pop();
            } else {
                break;
            }
        }
        let parent = self.section_stack.last().copied();
        let base = id.clone().unwrap_or_else(|| text::anchor(&title));
        let n = self.anchors.entry(base.clone()).or_insert(0);
        let anchor = if *n == 0 { base.clone() } else { format!("{base}-{n}") };
        *n += 1;
        let idx = self.sections.len();
        self.sections.push(Section {
            anchor,
            title: title.clone(),
            level,
            line: inl.line,
            parent,
        });
        let mut kind = classify_section(&title);
        if kind == SectionKind::Normal {
            if let Some(p) = parent {
                if self.section_kinds[p] != SectionKind::Normal {
                    kind = self.section_kinds[p];
                }
            }
        }
        self.section_kinds.push(kind);
        self.section_stack.push(idx);
        if let Some((_, l)) = self.heading_req {
            if level <= l {
                self.heading_req = None;
            }
        }
        self.last_req = None;
        self.pending_target = None;
        self.caption = None;
        self.current_scenario = None;
        self.type_heading = None;
        // Clear MDG scopes that end at this heading level.
        if let Some((_, rl, _)) = &self.mdg_rule {
            if level <= *rl {
                self.mdg_rule = None;
            }
        }
        if let Some((_, bl)) = self.mdg_background {
            if level <= bl {
                self.mdg_background = None;
            }
        }
        if let Some((_, sl)) = self.mdg_scenario {
            if level <= sl {
                self.mdg_scenario = None;
            }
        }
        self.mdg_examples = None;

        if kind == SectionKind::Types && classify_section(&title) == SectionKind::Normal {
            let (label, alias) = crate::ident::split_alias(&title);
            self.type_heading = Some((label, alias, inl.line, level));
        }
        if kind == SectionKind::Normal {
            if let Some((rid, rest)) = self.leading_id(inl) {
                let r = self.add_requirement(rid, &rest, inl.line, inl.end_line, Some(level));
                self.heading_req = Some((r, level));
                self.last_req = Some(r);
                self.pending_tags.clear();
            } else if let Some((mdg, rest)) = crate::gherkin::match_mdg_heading(&title) {
                let tags = std::mem::take(&mut self.pending_tags);
                let target_req = self.heading_req.map(|(i, _)| i);
                match mdg {
                    crate::gherkin::MdgHeading::Feature => {
                        self.mdg_feature_tags = tags;
                    }
                    crate::gherkin::MdgHeading::Rule => {
                        self.mdg_rule = Some((rest, level, tags));
                    }
                    crate::gherkin::MdgHeading::Background => {
                        let bi = self.backgrounds.len();
                        self.backgrounds.push(Background {
                            name: (!rest.is_empty()).then_some(rest),
                            rule: self.mdg_rule.as_ref().map(|(r, _, _)| r.clone()),
                            line: inl.line,
                            steps: Vec::new(),
                        });
                        self.mdg_background = Some((bi, level));
                    }
                    crate::gherkin::MdgHeading::Scenario | crate::gherkin::MdgHeading::ScenarioOutline => {
                        let outline = mdg == crate::gherkin::MdgHeading::ScenarioOutline;
                        let mut all_tags = self.mdg_feature_tags.clone();
                        if let Some((_, _, rtags)) = &self.mdg_rule {
                            all_tags.extend(rtags.iter().cloned());
                        }
                        all_tags.extend(tags);
                        crate::gherkin::dedup_preserve(&mut all_tags);
                        let si = self.scenarios.len();
                        self.scenarios.push(Scenario {
                            name: (!rest.is_empty()).then_some(rest),
                            line: inl.line,
                            requirement: self.req_id(target_req),
                            outline,
                            rule: self.mdg_rule.as_ref().map(|(r, _, _)| r.clone()),
                            tags: all_tags,
                            given: Vec::new(),
                            when: Vec::new(),
                            then: Vec::new(),
                            examples: Vec::new(),
                            data_tables: Vec::new(),
                            doc_strings: Vec::new(),
                        });
                        if let Some(tr) = target_req {
                            self.requirements[tr].scenarios.push(si);
                        }
                        self.current_scenario = Some(si);
                        self.mdg_scenario = Some((si, level));
                    }
                    crate::gherkin::MdgHeading::Examples => {
                        if let Some((si, _)) = self.mdg_scenario {
                            if self.scenarios[si].outline {
                                self.mdg_examples = Some((si, (!rest.is_empty()).then_some(rest), inl.line, tags));
                            } else {
                                self.diags.push(
                                    Diagnostic::error(
                                        "RB0808",
                                        inl.line,
                                        self.lang.t(
                                            "`Examples:` heading can only be placed under a `Scenario Outline:`",
                                            "`Examples:` 見出しは `Scenario Outline:` の下にのみ置けます",
                                        ),
                                    )
                                    .req(self.scenarios[si].requirement.as_deref()),
                                );
                            }
                        } else {
                            self.diags.push(Diagnostic::error(
                                "RB0808",
                                inl.line,
                                self.lang.t(
                                    "`Examples:` heading has no enclosing `Scenario Outline:`",
                                    "`Examples:` 見出しを囲む `Scenario Outline:` がありません",
                                ),
                            ));
                        }
                    }
                }
            } else {
                self.pending_tags.clear();
            }
        }
        self.collect_links(inl, None);
    }

    fn glossary_line(&mut self, t: &str, line: usize) -> bool {
        let t = t.trim().trim_start_matches(['・', '*', '-']).trim();
        let mut split = None;
        for sep in ["：", ":", " — ", " – ", " - ", " = ", "＝", "\t"] {
            if let Some((a, b)) = t.split_once(sep) {
                if !a.trim().is_empty() && !b.trim().is_empty() && a.chars().count() <= 40 {
                    split = Some((a.trim().to_string(), b.trim().to_string()));
                    break;
                }
            }
        }
        let Some((term, def)) = split else {
            return false;
        };
        self.push_term(&term, &def, line);
        true
    }

    fn push_term(&mut self, term: &str, def: &str, line: usize) {
        let t = term.trim_matches(['*', '`', '「', '」']).trim();
        let (label, alias) = crate::ident::split_alias(t);
        let mut aliases: Vec<String> = alias.into_iter().collect();
        // `冪等（べきとう）` / `worktree（ワークツリー）`: a reading, not an identifier.
        let (label, reading) = match label.find(['（', '(']) {
            Some(p) if label.ends_with(['）', ')']) && p > 0 => {
                let close = label.char_indices().last().map(|(i, _)| i).unwrap_or(label.len());
                let open_len = label[p..].chars().next().map(char::len_utf8).unwrap_or(1);
                (label[..p].trim().to_string(), Some(label[p + open_len..close].trim().to_string()))
            }
            _ => (label, None),
        };
        aliases.extend(reading.filter(|r| !r.is_empty()));
        let mut main = label.clone();
        for sep in [" / ", "／", "、", "/"] {
            if main.contains(sep) {
                let mut parts = main.split(sep).map(|s| s.trim().to_string());
                let first = parts.next().unwrap_or_default();
                aliases.extend(parts.filter(|p| !p.is_empty()));
                main = first;
                break;
            }
        }
        self.glossary.push(Term {
            term: main,
            aliases,
            definition: text::squash(def),
            line,
        });
    }

    fn inline_definitions(&mut self, display: &str, line: usize) {
        static R: OnceLock<Regex> = OnceLock::new();
        let re = R.get_or_init(|| Regex::new(r"「([^」]{1,30})」とは[、,]?\s*(.+?)(?:をいう|を指す|のことである|のこと|である)").unwrap());
        static E: OnceLock<Regex> = OnceLock::new();
        let en = E.get_or_init(|| Regex::new(r#"(?:^|\s)"([^"]{1,30})"\s+means\s+(.+?)(?:\.|$)"#).unwrap());
        for c in re.captures_iter(display).chain(en.captures_iter(display)) {
            let term = c.get(1).unwrap().as_str();
            if self.glossary.iter().any(|t| t.term == term) {
                continue;
            }
            self.push_term(term, c.get(2).unwrap().as_str(), line);
        }
    }

    fn type_line(&mut self, t: &str, line: usize) -> bool {
        let t = t.trim();
        if let Some((name, values)) = t.split_once(['：', ':']) {
            let (label, alias) = crate::ident::split_alias(name.trim().trim_matches(['*', '`']));
            if label.is_empty() || values.trim().is_empty() {
                return false;
            }
            self.raw_types.push(RawType {
                label,
                alias,
                values: values.trim().to_string(),
                line,
            });
            return true;
        }
        // A bare value under a type sub-heading (`### Plan` then `- Free`).
        if let Some((label, alias, hline, _)) = self.type_heading.clone() {
            if let Some(rt) = self.raw_types.iter_mut().rev().find(|r| r.line == hline) {
                rt.values.push_str(" | ");
                rt.values.push_str(t);
            } else {
                self.raw_types.push(RawType {
                    label,
                    alias,
                    values: t.to_string(),
                    line: hline,
                });
            }
            let _ = line;
            return true;
        }
        false
    }

    fn apply_clause(&mut self, target: usize, kind: ClauseKind, val: &str, inl: &Inlines, children: &[Block]) {
        let line = inl.line;
        match kind {
            ClauseKind::Rationale => self.requirements[target].rationale.push(text::squash(val)),
            ClauseKind::Hint => self.requirements[target].hints.push(text::squash(val)),
            ClauseKind::Priority => self.requirements[target].priority = Some(text::squash(val)),
            ClauseKind::Schedule => {
                let raw = val.trim().trim_matches('`').trim();
                match Schedule::parse(raw) {
                    Some(sched) => self.requirements[target].schedule = Some(sched),
                    None => {
                        let rid = self.requirements[target].id.clone();
                        self.diags.push(
                            Diagnostic::error(
                                "RB0214",
                                line,
                                format!("{} `{raw}`", self.lang.t("invalid verification schedule:", "無効な検証スケジュールです:")),
                            )
                            .req(Some(&rid))
                            .help(
                                self.lang
                                    .t("use `always`, `heavy`, or `manual`", "`always`、`heavy`、`manual` のいずれかを指定してください"),
                            ),
                        );
                    }
                }
            }
            ClauseKind::Skip => {
                let reason = text::squash(val);
                let reason = if reason.is_empty() {
                    self.lang.t("skipped", "スキップ").to_string()
                } else {
                    reason
                };
                self.requirements[target].skip = Some(reason);
            }
            ClauseKind::Lock => {
                let rid = self.requirements[target].id.clone();
                let codes = inl.codes();
                let mut globs: Vec<String> = if codes.is_empty() {
                    clauses::split_list(val)
                } else {
                    codes.iter().map(|c| c.trim().to_string()).collect()
                };
                for c in children {
                    if let Block::List { items, .. } = c {
                        for it in items {
                            let cs = it.text.codes();
                            if cs.is_empty() {
                                globs.extend(clauses::split_list(&it.text.plain()));
                            } else {
                                globs.extend(cs.iter().map(|c| c.trim().to_string()));
                            }
                        }
                    }
                }
                if globs.is_empty() {
                    self.diags.push(
                        Diagnostic::warning(
                            "RB0216",
                            line,
                            self.lang.t("lock clause has no glob pattern", "ロック句にグロブパターンがありません"),
                        )
                        .req(Some(&rid))
                        .help(self.lang.t(
                            "list file globs to lock in backticks, e.g. `tests/checkout/**`",
                            "ロック対象のファイルグロブをバッククォートで指定してください（例: `tests/checkout/**`）",
                        )),
                    );
                }
                for g in globs {
                    if !crate::ignore::is_valid_lock_glob(&g) {
                        self.diags.push(
                            Diagnostic::warning(
                                "RB0216",
                                line,
                                format!(
                                    "{} `{g}`",
                                    self.lang.t("unsafe or invalid lock glob pattern:", "安全でない、または無効なロックグロブです:")
                                ),
                            )
                            .req(Some(&rid))
                            .help(self.lang.t(
                                "use only alphanumeric characters and `* ? / . _ - [ ]`",
                                "英数字と `* ? / . _ - [ ]` のみを使用してください",
                            )),
                        );
                    } else {
                        self.requirements[target].locks.push(g);
                    }
                }
            }
            ClauseKind::Property => {
                let rid = self.requirements[target].id.clone();
                let codes = inl.codes();
                if codes.is_empty() {
                    self.diags.push(
                        Diagnostic::warning(
                            "RB0211",
                            line,
                            self.lang.t(
                                "property clause has no command in backticks",
                                "プロパティ句にコマンド（バッククォート）がありません",
                            ),
                        )
                        .req(Some(&rid))
                        .help(self.lang.t(
                            "write the property test command in backticks, e.g. `cargo test --test props`",
                            "プロパティテストのコマンドをバッククォートで書いてください（例: `cargo test --test props`）",
                        )),
                    );
                } else {
                    let timeout_secs = parse_inline_timeout(val);
                    for cmd in codes {
                        let cmd = cmd.trim();
                        if !cmd.is_empty() {
                            self.requirements[target].properties.push(PropertyCheck {
                                command: cmd.to_string(),
                                timeout_secs,
                                line,
                            });
                        }
                    }
                }
            }
            ClauseKind::Proof => {
                let rid = self.requirements[target].id.clone();
                let codes = inl.codes();
                let items: Vec<String> = if codes.is_empty() {
                    let t = val.trim();
                    if t.is_empty() {
                        Vec::new()
                    } else {
                        vec![t.to_string()]
                    }
                } else {
                    codes.iter().map(|c| c.trim().to_string()).collect()
                };
                if items.is_empty() {
                    self.diags.push(
                        Diagnostic::error(
                            "RB0215",
                            line,
                            self.lang.t("proof clause has no prover target", "証明句に証明ターゲットがありません"),
                        )
                        .req(Some(&rid))
                        .help(self.lang.t(
                            "specify prover and fully qualified target, e.g. `lean4 Proofs.Termination.loop_terminates`",
                            "証明系と完全修飾ターゲットを指定してください（例: `lean4 Proofs.Termination.loop_terminates`）",
                        )),
                    );
                }
                for item in items {
                    match parse_proof_spec(&item) {
                        Ok((prover, target_name)) => {
                            self.requirements[target].proofs.push(ProofRef {
                                prover,
                                target: target_name,
                                line,
                            });
                        }
                        Err(msg) => {
                            self.diags.push(Diagnostic::error("RB0215", line, msg).req(Some(&rid)).help(self.lang.t(
                                "use `lean4 Module.Submodule.theorem_name` (supported provers: lean4)",
                                "`lean4 Module.Submodule.theorem_name` 形式で書いてください（対応証明系: lean4）",
                            )));
                        }
                    }
                }
            }
            ClauseKind::Review => {
                let codes = inl.codes();
                let mut command = None;
                let mut prompt = text::squash(val);
                if let Some(first_code) = codes.first() {
                    // Optional explicit reviewer command when clause starts with `` `cmd` prompt ``
                    let trimmed = val.trim();
                    let backtick_prefix = format!("`{first_code}`");
                    if let Some(rest) = trimmed.strip_prefix(&backtick_prefix) {
                        let rest_clean = text::squash(rest);
                        if !rest_clean.is_empty() {
                            command = Some(first_code.trim().to_string());
                            prompt = rest_clean;
                        }
                    }
                }
                if !prompt.is_empty() {
                    let timeout_secs = parse_inline_timeout(val);
                    self.requirements[target].reviews.push(ReviewCriterion {
                        prompt,
                        command,
                        timeout_secs,
                        line,
                    });
                }
            }
            ClauseKind::Human => {
                let instruction = text::squash(val);
                if !instruction.is_empty() {
                    self.requirements[target].humans.push(HumanCriterion { instruction, line });
                }
            }
            ClauseKind::Bind => {
                let codes = inl.codes();
                if codes.is_empty() {
                    self.diags.push(
                        Diagnostic::warning(
                            "RB0211",
                            line,
                            self.lang
                                .t("bind clause has no target in backticks", "照合句にバッククォートで囲んだ対象がありません"),
                        )
                        .req(Some(&self.requirements[target].id))
                        .help(self.lang.t(
                            "write the target as meta-lang, e.g. `cli \"sh scripts/fee.sh {plan} {amount}\"`",
                            "meta-lang で対象を書いてください（例: `cli \"sh scripts/fee.sh {plan} {amount}\"`）",
                        )),
                    );
                }
                for c in codes {
                    let c = c.trim();
                    let c = c.strip_prefix("bind ").unwrap_or(c);
                    self.requirements[target].binds.push(c.to_string());
                }
            }
            ClauseKind::Trace => {
                let codes = inl.codes();
                let mut globs: Vec<String> = if codes.is_empty() {
                    clauses::split_list(val)
                } else {
                    codes.iter().map(|c| c.to_string()).collect()
                };
                for c in children {
                    if let Block::List { items, .. } = c {
                        for it in items {
                            let cs = it.text.codes();
                            if cs.is_empty() {
                                globs.extend(clauses::split_list(&it.text.plain()));
                            } else {
                                globs.extend(cs.iter().map(|c| c.to_string()));
                            }
                        }
                    }
                }
                self.requirements[target].traces.extend(globs);
            }
            ClauseKind::Depends => {
                let from = Some(self.requirements[target].id.clone());
                for d in clauses::split_list(val) {
                    let d = d.trim_matches(['[', ']', '*']).to_string();
                    if id_re().is_match(&d) {
                        self.requirements[target].depends.push(d.clone());
                        self.references.push(Reference {
                            from: from.clone(),
                            target: d,
                            kind: "requirement".to_string(),
                            line,
                            resolved: false,
                        });
                    }
                }
            }
            ClauseKind::Verify => {
                let rid = Some(self.requirements[target].id.clone());
                let mut found = 0;
                for c in inl.codes() {
                    self.push_embedded(rid.clone(), c, line, "inline", EmbeddedScope::Requirement);
                    found += 1;
                }
                found += self.verify_children(children, target);
                if found == 0 {
                    self.diags.push(
                        Diagnostic::warning(
                            "RB0211",
                            line,
                            self.lang
                                .t("verify clause has no machine-checkable snippet", "検証句に機械判定できるスニペットがありません"),
                        )
                        .req(rid.as_deref())
                        .help(self.lang.t(
                            "write the check as meta-lang in backticks, e.g. `files \"src/**\" must not contain /parseFloat/`",
                            "meta-lang の検査をバッククォートで書いてください（例: `files \"src/**\" must not contain /parseFloat/`）",
                        )),
                    );
                }
            }
            ClauseKind::Acceptance => {
                let si = self.scenarios.len();
                self.scenarios.push(Scenario {
                    name: Some(text::squash(val)).filter(|s| !s.is_empty()),
                    line,
                    requirement: Some(self.requirements[target].id.clone()),
                    outline: false,
                    rule: self.mdg_rule.as_ref().map(|(r, _, _)| r.clone()),
                    tags: std::mem::take(&mut self.pending_tags),
                    given: Vec::new(),
                    when: Vec::new(),
                    then: Vec::new(),
                    examples: Vec::new(),
                    data_tables: Vec::new(),
                    doc_strings: Vec::new(),
                });
                self.requirements[target].scenarios.push(si);
                self.current_scenario = Some(si);
                for c in children {
                    if let Block::List { items, .. } = c {
                        for it in items {
                            if let Some((k, v)) = clauses::parse_clause(&it.text.display()) {
                                self.step(Some(target), k, &v, it.line);
                                self.attach_step_args(&it.children);
                            }
                        }
                    }
                }
            }
            ClauseKind::Given | ClauseKind::When | ClauseKind::Then | ClauseKind::And => {
                self.step(Some(target), kind, val, line);
                self.attach_step_args(children);
            }
            ClauseKind::Initial | ClauseKind::Terminal | ClauseKind::Policy | ClauseKind::Otherwise => self.decl(kind, val, line),
            ClauseKind::Note => {}
        }
    }

    fn verify_children(&mut self, children: &[Block], target: usize) -> usize {
        let rid = Some(self.requirements[target].id.clone());
        let mut n = 0;
        for c in children {
            match c {
                Block::List { items, .. } => {
                    for it in items {
                        for code in it.text.codes() {
                            self.push_embedded(rid.clone(), code, it.line, "inline", EmbeddedScope::Requirement);
                            n += 1;
                        }
                        n += self.verify_children(&it.children, target);
                    }
                }
                Block::Code { lang, text, body_line, .. } if code_lang(lang) == "meta" || lang.is_empty() => {
                    self.meta_block(text, *body_line, Some(target));
                    n += 1;
                }
                _ => {}
            }
        }
        n
    }

    fn attach_step_args(&mut self, children: &[Block]) {
        let Some(si) = self.current_scenario else { return };
        let sc = &mut self.scenarios[si];
        let step_index = sc.step_count().saturating_sub(1);
        for c in children {
            match c {
                Block::Table(t) => {
                    let mut rows = Vec::new();
                    rows.push(t.header.cells.iter().map(|x| text::squash(&x.plain())).collect());
                    for r in &t.rows {
                        rows.push(r.cells.iter().map(|x| text::squash(&x.plain())).collect());
                    }
                    sc.data_tables.push(StepDataTable {
                        step_index,
                        line: t.line,
                        rows,
                    });
                }
                Block::Code { lang, text, body_line, .. } => {
                    let media = lang.trim();
                    sc.doc_strings.push(StepDocString {
                        step_index,
                        line: *body_line,
                        media_type: (!media.is_empty()).then(|| media.to_string()),
                        content: text.trim_end_matches('\n').to_string(),
                    });
                }
                _ => {}
            }
        }
    }

    fn step(&mut self, target: Option<usize>, kind: ClauseKind, val: &str, line: usize) {
        let val = text::squash(val);
        if let Some((bi, _)) = self.mdg_background {
            self.backgrounds[bi].steps.push(val);
            return;
        }
        let need_new = match self.current_scenario {
            None => true,
            Some(si) => {
                let s = &self.scenarios[si];
                (kind == ClauseKind::Given && (!s.when.is_empty() || !s.then.is_empty())) || s.requirement != self.req_id(target)
            }
        };
        if need_new {
            let si = self.scenarios.len();
            self.scenarios.push(Scenario {
                name: None,
                line,
                requirement: self.req_id(target),
                outline: false,
                rule: self.mdg_rule.as_ref().map(|(r, _, _)| r.clone()),
                tags: std::mem::take(&mut self.pending_tags),
                given: Vec::new(),
                when: Vec::new(),
                then: Vec::new(),
                examples: Vec::new(),
                data_tables: Vec::new(),
                doc_strings: Vec::new(),
            });
            if let Some(t) = target {
                self.requirements[t].scenarios.push(si);
            }
            self.current_scenario = Some(si);
        }
        let si = self.current_scenario.unwrap();
        let s = &mut self.scenarios[si];
        match kind {
            ClauseKind::Given => s.given.push(val),
            ClauseKind::When => s.when.push(val),
            ClauseKind::Then => s.then.push(val),
            _ => {
                // `And` continues the last non-empty step list.
                if !s.then.is_empty() {
                    s.then.push(val)
                } else if !s.when.is_empty() {
                    s.when.push(val)
                } else {
                    s.given.push(val)
                }
            }
        }
    }

    fn decl(&mut self, kind: ClauseKind, val: &str, line: usize) {
        let Some(sec) = self.section() else { return };
        let d = self.decls.entry(sec).or_default();
        match kind {
            ClauseKind::Initial => d.initial = Some((text::squash(val).trim_matches('`').to_string(), line)),
            ClauseKind::Terminal => {
                for v in val.split([',', '、', '，', '|', '/']) {
                    let v = v.trim().trim_matches('`').trim();
                    if !v.is_empty() {
                        d.terminal.push((v.to_string(), line));
                    }
                }
            }
            ClauseKind::Otherwise => d.otherwise = clauses::otherwise_value(val).map(str::to_string),
            _ => {
                let l = val.to_lowercase();
                d.first_match = l.contains("first") || l.contains("上から") || l.contains("先勝ち") || l.contains("上の行");
            }
        }
    }

    fn push_embedded(&mut self, req: Option<String>, source: &str, line: usize, kind: &str, scope: EmbeddedScope) -> usize {
        let first = source.split_whitespace().next().unwrap_or("");
        let formal = matches!(first, "law" | "decision" | "machine");
        let idx = self.embedded.len();
        self.embedded.push(Embedded {
            requirement: req.clone(),
            source: source.to_string(),
            line,
            kind: kind.to_string(),
            scope,
            formal,
        });
        if let Some(r) = req {
            if let Some(ri) = self.requirements.iter().position(|x| x.id == r) {
                self.requirements[ri].checks.push(idx);
            }
        }
        idx
    }

    /// Split a ```meta block into top-level items and place each one.
    fn meta_block(&mut self, text: &str, body_line: usize, scope_req: Option<usize>) {
        let mut chunks: Vec<(usize, String)> = Vec::new();
        let mut depth: i32 = 0;
        for (i, l) in text.lines().enumerate() {
            let t = l.trim_start();
            let starts_item = depth == 0
                && !t.is_empty()
                && !t.starts_with("//")
                && t.split_whitespace().next().is_some_and(|w| {
                    matches!(
                        w,
                        "type"
                            | "symmetric"
                            | "fn"
                            | "include"
                            | "let"
                            | "law"
                            | "decision"
                            | "machine"
                            | "req"
                            | "file"
                            | "files"
                            | "added"
                            | "each"
                            | "layers"
                            | "json"
                            | "run"
                            | "cases"
                            | "forall"
                            | "protect"
                            | "tier"
                            | "base"
                            | "proof"
                            | "adr"
                            | "component"
                            | "waive"
                    )
                });
            if starts_item || chunks.is_empty() {
                chunks.push((body_line + i, String::new()));
            }
            let c = chunks.last_mut().unwrap();
            c.1.push_str(l);
            c.1.push('\n');
            let mut in_str = false;
            for ch in l.chars() {
                match ch {
                    '"' => in_str = !in_str,
                    '{' if !in_str => depth += 1,
                    '}' if !in_str => depth -= 1,
                    _ => {}
                }
            }
        }
        let rid = self.req_id(scope_req);
        for (line, src) in chunks {
            let first = src.split_whitespace().next().unwrap_or("");
            if src.trim().is_empty() || src.trim_start().starts_with("//") && src.lines().all(|l| l.trim().is_empty() || l.trim_start().starts_with("//")) {
                continue;
            }
            let scope = match first {
                "type" | "symmetric" | "fn" | "include" => EmbeddedScope::Top,
                "req" | "protect" | "tier" | "base" | "proof" | "adr" | "component" | "waive" | "let" => EmbeddedScope::Spec,
                _ if rid.is_some() => EmbeddedScope::Requirement,
                _ => EmbeddedScope::Spec,
            };
            let req = if scope == EmbeddedScope::Requirement { rid.clone() } else { None };
            self.push_embedded(req, src.trim_end(), line, "block", scope);
        }
    }

    fn paragraph(&mut self, p: &Inlines, parent: Option<usize>) {
        let display = p.display();
        let line = p.line;
        let kind = self.kind();
        if parent.is_none() && kind == SectionKind::Glossary {
            let mut any = false;
            for (i, l) in display.lines().enumerate() {
                any |= self.glossary_line(l, line + i);
            }
            if any {
                return;
            }
        }
        let decl_clause = matches!(
            clauses::parse_clause(&display),
            Some((ClauseKind::Initial | ClauseKind::Terminal | ClauseKind::Policy | ClauseKind::Otherwise, _))
        );
        if parent.is_none() && kind == SectionKind::Types && !decl_clause {
            let mut any = false;
            for (i, l) in display.lines().enumerate() {
                any |= self.type_line(l, line + i);
            }
            if any {
                return;
            }
        }
        self.inline_definitions(&display, line);
        self.collect_links(p, parent.or(self.heading_req.map(|h| h.0)));
        // MDG tag paragraph (`@smoke` `@negative` or `@smoke @negative`).
        if parent.is_none() {
            if let Some(tags) = crate::gherkin::parse_mdg_tags(p) {
                for t in &tags {
                    if !crate::gherkin::is_valid_tag(t) {
                        self.diags.push(Diagnostic::warning(
                            "RB0805",
                            line,
                            format!("{} `{t}`", self.lang.t("malformed Gherkin tag:", "不正な Gherkin タグです:")),
                        ));
                    } else {
                        self.pending_tags.push(t.clone());
                    }
                }
                return;
            }
        }
        // A paragraph whose every line is a clause (`初期状態: …` / `終了状態: …`).
        let lines: Vec<&str> = display.lines().filter(|l| !l.trim().is_empty()).collect();
        if lines.len() > 1 && lines.iter().all(|l| clauses::parse_clause(l).is_some()) {
            for sub in split_lines(p) {
                if !sub.is_empty() {
                    self.paragraph(&sub, parent);
                }
            }
            return;
        }
        if let Some((k, v)) = clauses::parse_clause(&display) {
            if matches!(k, ClauseKind::Initial | ClauseKind::Terminal | ClauseKind::Policy | ClauseKind::Otherwise) {
                self.decl(k, &v, line);
                return;
            }
            let target = parent.or(self.pending_target).or(self.heading_req.map(|h| h.0));
            if let Some(t) = target {
                self.apply_clause(t, k, &v, p, &[]);
                return;
            }
            if matches!(k, ClauseKind::Given | ClauseKind::When | ClauseKind::Then | ClauseKind::And) {
                self.step(None, k, &v, line);
                return;
            }
            if k == ClauseKind::Note {
                return;
            }
        }
        if parent.is_none() {
            if let Some((id, rest)) = self.leading_id(p) {
                let r = self.add_requirement(id, &rest, line, p.end_line, None);
                self.pending_target = Some(r);
                self.last_req = Some(r);
                return;
            }
        }
        self.pending_target = None;
        let t = text::trim_punct(&display);
        let caption_like = display.trim_end().ends_with([':', '：']) || {
            let l = t.to_lowercase();
            [
                "判定表",
                "決定表",
                "デシジョンテーブル",
                "decision table",
                "状態遷移",
                "state transition",
                "transition table",
            ]
            .iter()
            .any(|k| l.contains(k))
        };
        if caption_like {
            let lines: Vec<String> = display.lines().map(text::squash).filter(|l| !l.is_empty()).collect();
            self.caption = Some((lines.join("\n"), line));
        }
        if let Some(r) = parent.or(self.heading_req.map(|h| h.0)) {
            self.append_text(r, &display, line);
            return;
        }
        self.collect_refs(&display, line, None);
        self.statements_in(&display, line);
        self.collect_sentences(&display, line, None);
    }

    fn item(&mut self, it: &Item, parent: Option<usize>) {
        let display = it.text.display();
        let line = it.line;
        let kind = self.kind();
        if parent.is_none() && kind == SectionKind::Glossary && self.glossary_line(&display, line) {
            return;
        }
        if parent.is_none() && kind == SectionKind::Types && self.type_line(&display, line) {
            return;
        }
        self.inline_definitions(&display, line);
        self.collect_links(&it.text, parent);
        if let Some((k, v)) = clauses::parse_clause(&display) {
            if matches!(k, ClauseKind::Initial | ClauseKind::Terminal | ClauseKind::Policy | ClauseKind::Otherwise) {
                self.decl(k, &v, line);
                return;
            }
            let target = parent.or(self.pending_target).or(self.heading_req.map(|h| h.0));
            if let Some(t) = target {
                self.apply_clause(t, k, &v, &it.text, &it.children);
                return;
            }
            if matches!(k, ClauseKind::Given | ClauseKind::When | ClauseKind::Then | ClauseKind::And) {
                let sc_target = self.mdg_scenario.and_then(|(si, _)| {
                    self.scenarios[si]
                        .requirement
                        .as_deref()
                        .and_then(|rid| self.requirements.iter().position(|r| r.id == rid))
                });
                self.step(sc_target, k, &v, line);
                self.attach_step_args(&it.children);
                return;
            }
            if k == ClauseKind::Acceptance {
                self.current_scenario = None;
                let si = self.scenarios.len();
                self.scenarios.push(Scenario {
                    name: Some(text::squash(&v)).filter(|s| !s.is_empty()),
                    line,
                    requirement: None,
                    outline: false,
                    rule: self.mdg_rule.as_ref().map(|(r, _, _)| r.clone()),
                    tags: std::mem::take(&mut self.pending_tags),
                    given: Vec::new(),
                    when: Vec::new(),
                    then: Vec::new(),
                    examples: Vec::new(),
                    data_tables: Vec::new(),
                    doc_strings: Vec::new(),
                });
                self.current_scenario = Some(si);
                self.walk(&it.children, None);
                return;
            }
            if k == ClauseKind::Note {
                return;
            }
        }
        if let Some((id, rest)) = self.leading_id(&it.text) {
            let r = self.add_requirement(id, &rest, line, it.text.end_line, None);
            self.pending_target = None;
            self.last_req = Some(r);
            self.walk(&it.children, Some(r));
            return;
        }
        if let Some(r) = parent.or(self.heading_req.map(|h| h.0)) {
            self.append_text(r, &display, line);
            self.walk(&it.children, Some(r));
            return;
        }
        self.collect_refs(&display, line, None);
        self.statements_in(&display, line);
        self.collect_sentences(&display, line, None);
        self.walk(&it.children, None);
    }

    fn table(&mut self, t: &Table, parent: Option<usize>) {
        // MDG `#### Examples:` table directly attached to an active Scenario Outline
        // takes precedence even if its columns look like `from | event | to`.
        if let Some((si, ex_name, ex_line, ex_tags)) = self.mdg_examples.take() {
            let headers: Vec<String> = t.header.cells.iter().map(|c| text::squash(&c.plain())).collect();
            let rows: Vec<ExampleRow> = t
                .rows
                .iter()
                .map(|r| ExampleRow {
                    line: r.line,
                    cells: r.cells.iter().map(|c| text::squash(&c.plain())).collect(),
                })
                .collect();
            self.scenarios[si].examples.push(ExampleTable {
                name: ex_name,
                line: ex_line,
                tags: ex_tags,
                headers,
                rows,
            });
            return;
        }
        // A decision or transition table stays one even inside a glossary or types section.
        let modelish = tables::has_arrow(&t.header)
            || tables::is_transition_header(&t.header)
            || self.caption.as_ref().is_some_and(|(c, _)| tables::is_decision_caption(c));
        let kind = if modelish { SectionKind::Normal } else { self.kind() };
        if parent.is_none() && kind == SectionKind::Glossary && t.header.cells.len() >= 2 {
            for row in &t.rows {
                if row.cells.len() >= 2 {
                    let term = row.cells[0].plain();
                    let def = row.cells[1].plain();
                    if !term.trim().is_empty() {
                        self.push_term(&term, &def, row.line);
                    }
                }
            }
            return;
        }
        if parent.is_none() && kind == SectionKind::Types && t.header.cells.len() >= 2 {
            for row in &t.rows {
                if row.cells.len() >= 2 {
                    let (label, alias) = crate::ident::split_alias(row.cells[0].plain().trim());
                    self.raw_types.push(RawType {
                        label,
                        alias,
                        values: row.cells[1].display(),
                        line: row.line,
                    });
                }
            }
            return;
        }
        let caption = self.caption.take().filter(|(_, l)| t.line.saturating_sub(*l) <= 3).map(|(c, _)| c);
        let heading = self.heading_text();
        let is_machine = tables::is_transition_header(&t.header);
        let is_decision = !is_machine && (tables::has_arrow(&t.header) || caption.as_deref().is_some_and(tables::is_decision_caption));
        if is_machine || is_decision {
            let (owner, nested) = self.model_scope(parent);
            let req = self.req_id(owner);
            self.raw_tables.push(RawTable {
                table: t.clone(),
                caption,
                heading,
                section: self.section(),
                req,
                nested,
                machine: is_machine,
            });
        }
    }

    fn code(&mut self, info: &str, text: &str, body_line: usize, parent: Option<usize>) {
        let l = code_lang(info);
        if l == "meta" {
            // ```meta example / ignore / no-check: illustration, not part of the gate.
            if info
                .split_whitespace()
                .skip(1)
                .any(|f| matches!(f.trim_matches(['{', '}', ',', '.']), "example" | "ignore" | "no-check" | "nocheck" | "skip"))
            {
                return;
            }
            // A complete program (`spec name { ... }`) stands on its own.
            if text.lines().any(|l| l.starts_with("spec ") && l.trim_end().ends_with('{')) {
                let req = self.req_id(self.scope(parent));
                self.push_embedded(req, text.trim_end(), body_line, "program", EmbeddedScope::Program);
                return;
            }
            let scope = self.scope(parent);
            self.meta_block(text, body_line, scope);
        } else if l == "mermaid" && text.trim_start().starts_with("stateDiagram") {
            let (owner, nested) = self.model_scope(parent);
            let req = self.req_id(owner);
            self.raw_mermaid.push(RawMermaid {
                text: text.to_string(),
                body_line,
                heading: self.heading_text(),
                section: self.section(),
                req,
                nested,
            });
        } else if matches!(l.as_str(), "gherkin" | "feature" | "cucumber") {
            let target = self.scope(parent);
            self.current_scenario = None;
            let parsed = crate::gherkin::parse_gherkin(text, body_line, self.lang, self.req_id(target));
            self.diags.extend(parsed.diags);
            self.backgrounds.extend(parsed.backgrounds);
            for mut sc in parsed.scenarios {
                if sc.rule.is_none() {
                    sc.rule = self.mdg_rule.as_ref().map(|(r, _, _)| r.clone());
                }
                if !self.pending_tags.is_empty() {
                    let mut tags = std::mem::take(&mut self.pending_tags);
                    tags.extend(sc.tags);
                    crate::gherkin::dedup_preserve(&mut tags);
                    sc.tags = tags;
                }
                let si = self.scenarios.len();
                self.scenarios.push(sc);
                if let Some(tg) = target {
                    self.requirements[tg].scenarios.push(si);
                }
            }
        }
    }

    pub fn walk(&mut self, blocks: &[Block], parent: Option<usize>) {
        for b in blocks {
            match b {
                Block::Heading { level, text, id } => {
                    if parent.is_none() {
                        self.heading(*level, text, id)
                    }
                }
                Block::Paragraph(p) => self.paragraph(p, parent),
                Block::List { items, .. } => {
                    for it in items {
                        self.item(it, parent);
                    }
                }
                Block::Table(t) => self.table(t, parent),
                Block::Code { lang, text, body_line, .. } => self.code(lang, text, *body_line, parent),
                Block::Html { .. } => {}
            }
        }
    }
}

/// Front matter → spec metadata.
fn spec_meta(src: &SourceFile, fm: Option<&FrontMatter>, lang: Lang, title: Option<String>, diags: &mut Vec<Diagnostic>) -> SpecMeta {
    let stem = std::path::Path::new(&src.path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("spec")
        .to_string();
    let name_raw = fm.and_then(|f| f.str("spec").or_else(|| f.str("name"))).map(str::to_string);
    let name = name_raw
        .clone()
        .and_then(|n| {
            let ok = n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && n.starts_with(|c: char| c.is_ascii_alphabetic());
            ok.then_some(n)
        })
        .or_else(|| {
            text::snake_case(&stem).map(|s| {
                // meta-lang lexes `4d` as a duration, so glue digit-led parts on.
                let mut out = String::new();
                for part in s.split('_') {
                    if !out.is_empty() && !part.starts_with(|c: char| c.is_ascii_digit()) {
                        out.push('-');
                    }
                    out.push_str(part);
                }
                out
            })
        })
        .unwrap_or_else(|| "spec".to_string());
    if let (Some(raw), Some(f)) = (&name_raw, fm) {
        if raw != &name {
            diags.push(
                Diagnostic::warning(
                    "RB0104",
                    f.line("spec").or(f.line("name")).unwrap_or(1),
                    format!("`spec: {raw}` is not a valid meta-lang spec name; using `{name}`"),
                )
                .help("use ASCII letters, digits, `-` and `_`, starting with a letter"),
            );
        }
    }
    let mut tier = fm.and_then(|f| f.str("tier")).unwrap_or("standard").to_string();
    if !matches!(tier.as_str(), "prototype" | "standard" | "critical") {
        diags.push(
            Diagnostic::warning(
                "RB0104",
                fm.and_then(|f| f.line("tier")).unwrap_or(1),
                format!("unknown tier `{tier}`; using `standard`"),
            )
            .help("use `prototype`, `standard` or `critical`"),
        );
        tier = "standard".to_string();
    }
    let min_coverage = fm.and_then(|f| f.str("coverage").or_else(|| f.str("min_coverage"))).and_then(|v| {
        let v = v.trim_end_matches('%');
        v.parse::<u32>().ok().map(|n| n.min(100))
    });
    if let Some(f) = fm {
        const KNOWN: &[&str] = &[
            "spec",
            "name",
            "title",
            "tier",
            "lang",
            "language",
            "version",
            "protect",
            "trace",
            "coverage",
            "min_coverage",
            "gate",
            "disable",
            "status",
            "owner",
            "owners",
            "author",
            "authors",
            "date",
            "updated",
            "description",
            "tags",
            "id",
            "rfc2119",
            "worker",
            "worker_command",
            "worker_prompt",
            "worker_workdir",
            "worker_timeout",
            "max_iterations",
            "stuck_threshold",
            "review_command",
        ];
        for (k, (_, line)) in &f.entries {
            if !KNOWN.contains(&k.as_str()) {
                // Other tools own most front matter keys; flag only likely typos.
                if let Some(s) = crate::lint::suggest(k, KNOWN) {
                    diags.push(
                        Diagnostic::warning(
                            "RB0104",
                            *line,
                            format!("{} `{k}`", lang.t("unknown front matter key", "不明な front matter キー")),
                        )
                        .help(format!("{} `{s}`?", lang.t("did you mean", "もしかして"))),
                    );
                }
            }
        }
        for (line, msg) in &f.errors {
            diags.push(Diagnostic::warning("RB0104", *line, format!("front matter: {msg}")));
        }
    }
    let worker_cmd = fm.and_then(|f| f.str("worker").or_else(|| f.str("worker_command"))).map(str::to_string);
    let worker_prompt = fm.and_then(|f| f.str("worker_prompt")).map(str::to_string);
    let worker_workdir = fm.and_then(|f| f.str("worker_workdir")).map(str::to_string);
    let worker_timeout = fm.and_then(|f| f.str("worker_timeout")).and_then(|v| {
        parse_duration_secs(v).or_else(|| {
            diags.push(Diagnostic::warning(
                "RB0104",
                fm.and_then(|f| f.line("worker_timeout")).unwrap_or(1),
                format!("invalid `worker_timeout: {v}`; expected integer seconds or duration like `30m`"),
            ));
            None
        })
    });
    let max_iterations = fm.and_then(|f| f.str("max_iterations")).and_then(|v| match v.parse::<usize>() {
        Ok(n) if n >= 1 => Some(n),
        _ => {
            diags.push(Diagnostic::warning(
                "RB0104",
                fm.and_then(|f| f.line("max_iterations")).unwrap_or(1),
                format!("invalid `max_iterations: {v}`; expected positive integer"),
            ));
            None
        }
    });
    let stuck_threshold = fm.and_then(|f| f.str("stuck_threshold")).and_then(|v| match v.parse::<usize>() {
        Ok(n) if n >= 1 => Some(n),
        _ => {
            diags.push(Diagnostic::warning(
                "RB0104",
                fm.and_then(|f| f.line("stuck_threshold")).unwrap_or(1),
                format!("invalid `stuck_threshold: {v}`; expected positive integer"),
            ));
            None
        }
    });
    let worker = if worker_cmd.is_some()
        || worker_prompt.is_some()
        || worker_workdir.is_some()
        || worker_timeout.is_some()
        || max_iterations.is_some()
        || stuck_threshold.is_some()
    {
        Some(WorkerSpec {
            command: worker_cmd,
            prompt: worker_prompt,
            workdir: worker_workdir,
            timeout_secs: worker_timeout,
            max_iterations,
            stuck_threshold,
        })
    } else {
        None
    };
    SpecMeta {
        name,
        title: fm.and_then(|f| f.str("title")).map(str::to_string).or(title),
        tier,
        lang,
        version: fm.and_then(|f| f.str("version")).map(str::to_string),
        protect: fm.map(|f| f.list("protect")).unwrap_or_default(),
        trace: fm.map(|f| f.list("trace")).unwrap_or_default(),
        min_coverage,
        gate: fm.and_then(|f| f.str("gate")).map(str::to_string),
        disable: fm.map(|f| f.list("disable")).unwrap_or_default(),
        worker,
        review_command: fm.and_then(|f| f.str("review_command")).map(str::to_string),
    }
}

pub struct Extracted {
    pub spec: Spec,
    pub diags: Vec<Diagnostic>,
    pub req_lines: HashMap<usize, Vec<usize>>,
    pub decl_sections: BTreeMap<usize, SectionDecl>,
    pub sentences: Vec<Sentence>,
}

/// Whether a requirement points at a model (`this decision table`, `these
/// transitions`, `次の遷移表`), so that proving the model proves it.
pub fn refers_to_model(r: &Requirement) -> bool {
    r.title.as_deref().is_some_and(mentions_model) || r.text.lines().any(mentions_model)
}

pub fn mentions_model(text: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\b(?:this|these|the following|following|the)\s+(?:[a-z-]+\s+){0,3}(?:tables?|transitions|rules|diagram|state machine|state chart|matrix)\b",
            r"|(?i)\b(?:decision|transition|state) (?:table|diagram)\b",
            r"|(?i)\b(?:as follows|the following)\s*[:.]?\s*$",
            r"|判定表|決定表|デシジョンテーブル|決定テーブル|判定テーブル|遷移表|遷移図|状態図",
            r"|(?:次|以下|下記)に(?:示す|示した|定める|従)",
            r"|(?:次|以下|下記|この|下|上)の?[^。、]{0,12}(?:表|図|遷移|規則|ルール|とおり|通り)",
        ))
        .unwrap()
    });
    re.is_match(text)
}

pub fn detect_lang(fm: Option<&FrontMatter>, src: &SourceFile) -> Lang {
    if let Some(l) = fm.and_then(|f| f.str("lang").or_else(|| f.str("language"))).and_then(Lang::parse) {
        return l;
    }
    if text::looks_japanese(&src.text) {
        Lang::Ja
    } else {
        Lang::En
    }
}

pub fn extract(src: &SourceFile, fm: Option<&FrontMatter>, doc: &Document, lang: Lang) -> Extracted {
    let mut w = Walk::new(src, lang);
    w.walk(&doc.blocks, None);
    let title = w.sections.iter().find(|s| s.level == 1).map(|s| s.title.clone());
    let mut diags = std::mem::take(&mut w.diags);
    let meta = spec_meta(src, fm, lang, title, &mut diags);

    let mut ids = crate::ident::Idents::default();
    let mut types = tables::build_types(&w.raw_types, &mut ids, lang, &mut diags);
    let mut decisions = Vec::new();
    let mut machines = Vec::new();
    let mut taken_names = std::collections::HashSet::new();
    for rt in &w.raw_tables {
        if rt.machine {
            if let Some(m) = tables::build_machine_table(rt, &w.decls, &mut ids, &mut types, &mut taken_names, lang, &mut diags) {
                machines.push(m);
            }
        } else if let Some(d) = tables::build_decision(rt, &w.decls, &w.constraints, &mut ids, &mut types, &mut taken_names, lang, &mut diags) {
            decisions.push(d);
        }
    }
    for rm in &w.raw_mermaid {
        if let Some(m) = tables::build_machine_mermaid(rm, &w.decls, &mut ids, &mut types, &mut taken_names, lang, &mut diags) {
            machines.push(m);
        }
    }
    machines.sort_by_key(|m| m.line);
    decisions.sort_by_key(|d| d.line);

    let mut requirements = w.requirements;
    for (i, d) in decisions.iter().enumerate() {
        if let Some(r) = &d.requirement {
            if let Some(req) = requirements.iter_mut().find(|x| &x.id == r) {
                req.decisions.push(i);
            }
        }
    }
    for (i, m) in machines.iter().enumerate() {
        if let Some(r) = &m.requirement {
            if let Some(req) = requirements.iter_mut().find(|x| &x.id == r) {
                req.machines.push(i);
            }
        }
    }

    // A lone `When …` / `前提: …` outside any requirement is prose, not a scenario.
    let mut remap: Vec<Option<usize>> = Vec::new();
    let mut kept = Vec::new();
    for s in std::mem::take(&mut w.scenarios) {
        let steps = s.given.len().min(1) + s.when.len().min(1) + s.then.len().min(1);
        if s.requirement.is_some() || s.outline || s.name.is_some() || steps >= 2 {
            remap.push(Some(kept.len()));
            kept.push(s);
        } else {
            remap.push(None);
        }
    }
    w.scenarios = kept;
    for r in requirements.iter_mut() {
        r.scenarios = r.scenarios.iter().filter_map(|&i| remap.get(i).copied().flatten()).collect();
    }

    // Resolve references.
    let ids_set: std::collections::HashSet<&str> = requirements.iter().map(|r| r.id.as_str()).collect();
    let prefixes: std::collections::HashSet<String> = requirements.iter().filter_map(|r| id_prefix(&r.id)).collect();
    let anchors: std::collections::HashSet<String> = w.sections.iter().map(|s| anchor_key(&s.anchor)).collect();
    let mut references = Vec::new();
    for mut r in w.references {
        match r.kind.as_str() {
            "requirement" => {
                r.resolved = ids_set.contains(r.target.as_str());
                // Ignore tokens like `UTF-8` whose prefix is not a requirement prefix.
                let explicit = requirements.iter().any(|q| Some(&q.id) == r.from.as_ref() && q.depends.contains(&r.target));
                if r.resolved || explicit || id_prefix(&r.target).is_some_and(|p| prefixes.contains(&p)) {
                    references.push(r);
                }
            }
            _ => {
                let key = anchor_key(&r.target);
                // GitHub suffixes repeated headings with `-1`, `-2`, …
                let base = key
                    .rsplit_once('-')
                    .filter(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
                    .map(|(b, _)| b.to_string());
                r.resolved = anchors.contains(&key) || base.is_some_and(|b| anchors.contains(&b));
                references.push(r);
            }
        }
    }

    let spec = Spec {
        schema: SCHEMA,
        source: SourceInfo {
            path: src.path.clone(),
            sha256: src.sha256(),
            lines: src.line_count(),
        },
        meta,
        sections: w.sections,
        glossary: w.glossary,
        types,
        requirements,
        statements: w.statements,
        decisions,
        machines,
        constraints: w.constraints,
        claims: Vec::new(),
        backgrounds: w.backgrounds,
        scenarios: w.scenarios,
        references,
        embedded: w.embedded,
        metrics: Metrics::default(),
    };
    Extracted {
        spec,
        diags,
        req_lines: w.req_lines,
        decl_sections: w.decls,
        sentences: w.sentences,
    }
}

/// Comparison key for heading anchors: percent-decoded, lowercased, with
/// emoji, variation selectors and punctuation removed, as GitHub renders them.
fn anchor_key(a: &str) -> String {
    let bytes = a.as_bytes();
    let mut raw = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&a[i + 1..i + 3], 16) {
                raw.push(b);
                i += 3;
                continue;
            }
        }
        raw.push(bytes[i]);
        i += 1;
    }
    let s = String::from_utf8_lossy(&raw);
    let mut out = String::new();
    for c in s.chars() {
        if c.is_alphanumeric() || c == '_' || c == '-' {
            out.extend(c.to_lowercase());
        } else if c == ' ' {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// `meta` for "```meta example", `gherkin` for "```Gherkin".
fn code_lang(info: &str) -> String {
    let l = info
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_start_matches('{')
        .trim_start_matches('.')
        .to_lowercase();
    if l == "meta-lang" {
        "meta".to_string()
    } else {
        l
    }
}

/// Split an inline run at its line breaks, keeping code spans intact.
fn split_lines(p: &Inlines) -> Vec<Inlines> {
    let mut out = vec![Inlines {
        spans: Vec::new(),
        line: p.line,
        end_line: p.line,
    }];
    for sp in &p.spans {
        let mut parts = sp.text.split('\n').peekable();
        while let Some(part) = parts.next() {
            if !part.is_empty() {
                let mut s = sp.clone();
                s.text = part.to_string();
                out.last_mut().unwrap().spans.push(s);
            }
            if parts.peek().is_some() {
                let l = out.last().unwrap().line + 1;
                out.push(Inlines {
                    spans: Vec::new(),
                    line: l,
                    end_line: l,
                });
            }
        }
    }
    out
}

/// `PAY` for `PAY-001`, `FR-API` for `FR-API-12`.
pub fn id_prefix(id: &str) -> Option<String> {
    let pos = id.rfind(['-', '_'])?;
    let tail = &id[pos + 1..];
    if tail.chars().next()?.is_ascii_digit() {
        Some(id[..pos].to_string())
    } else {
        None
    }
}

/// Strength helper for other modules.
pub fn strength_label(s: Option<Strength>) -> &'static str {
    s.map(Strength::keyword).unwrap_or("-")
}

/// Parse an integer seconds or duration suffix (`30s`, `5m`, `1h`).
pub fn parse_duration_secs(s: &str) -> Option<u64> {
    let s = s.trim();
    if let Some(v) = s.strip_suffix('s') {
        v.trim().parse::<u64>().ok().filter(|&n| n > 0)
    } else if let Some(v) = s.strip_suffix('m') {
        v.trim().parse::<u64>().ok().filter(|&n| n > 0).map(|n| n * 60)
    } else if let Some(v) = s.strip_suffix('h') {
        v.trim().parse::<u64>().ok().filter(|&n| n > 0).map(|n| n * 3600)
    } else {
        s.parse::<u64>().ok().filter(|&n| n > 0)
    }
}

fn parse_inline_timeout(val: &str) -> Option<u64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\btimeout\s+(\d+[smh]?)\b").unwrap());
    re.captures(val).and_then(|c| parse_duration_secs(&c[1]))
}

/// Validate and split a `Proof:` target like `lean4 Proofs.Termination.loop_terminates`
/// or `lean4:Proofs.Termination.loop_terminates`.
pub fn parse_proof_spec(raw: &str) -> Result<(String, String), String> {
    let trimmed = raw.trim();
    let (prover, target) = if let Some((p, t)) = trimmed.split_once(':') {
        (p.trim(), t.trim())
    } else {
        let mut parts = trimmed.split_whitespace();
        let p = parts.next().unwrap_or("");
        let t = parts.next().unwrap_or("");
        if parts.next().is_some() {
            return Err(format!("invalid proof target `{trimmed}` (unexpected extra tokens)"));
        }
        (p, t)
    };
    let prover_lc = prover.to_lowercase();
    if prover_lc != "lean4" {
        return Err(format!("unsupported prover `{prover}` (supported: lean4)"));
    }
    let segs: Vec<&str> = target.split('.').collect();
    if segs.len() < 2 {
        return Err(format!("invalid proof target `{target}` (expected fully qualified name like `Module.theorem`)"));
    }
    let valid_ident = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\'');
    if !segs.iter().all(|s| valid_ident(s)) {
        return Err(format!(
            "invalid proof target `{target}` (module/theorem segments must contain only ASCII identifier characters)"
        ));
    }
    Ok((prover_lc, target.to_string()))
}
