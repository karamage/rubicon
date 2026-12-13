//! Gherkin parser, multi-language dialects, Markdown-with-Gherkin (MDG) helpers,
//! tag-expression evaluator, and Pickle compiler.
//!
//! Inspired by `cucumber/gherkin` and `@cucumber/tag-expressions`, implemented
//! in pure deterministic Rust with zero network or runtime dependencies.

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::diag::{Diagnostic, Lang};
use crate::ir::*;
use crate::markdown::Inlines;

pub const PICKLES_SCHEMA: &str = "rubicon.pickles/v1";

// ---- Dialects (modeled on cucumber/gherkin's gherkin-languages.json) ----

#[derive(Clone, Copy, Debug)]
pub struct Dialect {
    pub code: &'static str,
    pub feature: &'static [&'static str],
    pub rule: &'static [&'static str],
    pub background: &'static [&'static str],
    pub scenario: &'static [&'static str],
    pub scenario_outline: &'static [&'static str],
    pub examples: &'static [&'static str],
    pub given: &'static [&'static str],
    pub when: &'static [&'static str],
    pub then: &'static [&'static str],
    pub and: &'static [&'static str],
    pub but: &'static [&'static str],
}

pub const DIALECTS: &[Dialect] = &[
    Dialect {
        code: "en",
        feature: &["Feature", "Business Need", "Ability"],
        rule: &["Rule"],
        background: &["Background"],
        scenario: &["Example", "Scenario"],
        scenario_outline: &["Scenario Outline", "Scenario Template"],
        examples: &["Examples", "Scenarios"],
        given: &["Given "],
        when: &["When "],
        then: &["Then "],
        and: &["And "],
        but: &["But "],
    },
    Dialect {
        code: "ja",
        feature: &["フィーチャ", "機能"],
        rule: &["ルール"],
        background: &["背景"],
        scenario: &["例", "サンプル", "シナリオ"],
        scenario_outline: &["シナリオアウトライン", "シナリオテンプレート", "テンプレ", "シナリオテンプレ"],
        examples: &["例", "サンプル"],
        given: &["前提"],
        when: &["もし"],
        then: &["ならば"],
        and: &["かつ"],
        but: &["しかし", "但し", "ただし"],
    },
    Dialect {
        code: "fr",
        feature: &["Fonctionnalité"],
        rule: &["Règle"],
        background: &["Contexte"],
        scenario: &["Exemple", "Scénario"],
        scenario_outline: &["Plan du scénario", "Plan du Scénario"],
        examples: &["Exemples"],
        given: &[
            "Soit ",
            "Sachant que ",
            "Sachant qu'",
            "Sachant ",
            "Etant donné que ",
            "Étant donné que ",
            "Etant donné ",
            "Étant donné ",
        ],
        when: &["Quand ", "Lorsque ", "Lorsqu'"],
        then: &["Alors ", "Donc "],
        and: &["Et que ", "Et qu'", "Et "],
        but: &["Mais que ", "Mais qu'", "Mais "],
    },
    Dialect {
        code: "de",
        feature: &["Funktionalität", "Funktion"],
        rule: &["Regel"],
        background: &["Grundlage", "Hintergrund", "Voraussetzungen", "Vorbedingungen"],
        scenario: &["Beispiel", "Szenario"],
        scenario_outline: &["Szenariogrundriss", "Szenarien"],
        examples: &["Beispiele"],
        given: &["Angenommen ", "Gegeben sei ", "Gegeben seien "],
        when: &["Wenn "],
        then: &["Dann "],
        and: &["Und "],
        but: &["Aber "],
    },
    Dialect {
        code: "es",
        feature: &["Característica", "Necesidad del negocio", "Requisito"],
        rule: &["Regla", "Regla de negocio"],
        background: &["Antecedentes"],
        scenario: &["Ejemplo", "Escenario"],
        scenario_outline: &["Esquema del escenario"],
        examples: &["Ejemplos"],
        given: &["Dado ", "Dada ", "Dados ", "Dadas "],
        when: &["Cuando "],
        then: &["Entonces "],
        and: &["Y ", "E "],
        but: &["Pero "],
    },
    Dialect {
        code: "pt",
        feature: &["Funcionalidade", "Característica", "Caracteristica"],
        rule: &["Regra"],
        background: &["Contexto", "Cenário de Fundo", "Cenario de Fundo", "Fundo"],
        scenario: &["Exemplo", "Cenário", "Cenario"],
        scenario_outline: &["Esquema do Cenário", "Esquema do Cenario"],
        examples: &["Exemplos", "Cenários", "Cenarios"],
        given: &["Dado ", "Dada ", "Dados ", "Dadas "],
        when: &["Quando "],
        then: &["Então ", "Entao "],
        and: &["E "],
        but: &["Mas "],
    },
    Dialect {
        code: "zh-CN",
        feature: &["功能"],
        rule: &["规则"],
        background: &["背景"],
        scenario: &["场景", "剧本"],
        scenario_outline: &["场景大纲", "剧本大纲"],
        examples: &["例子"],
        given: &["假如", "假设", "假定"],
        when: &["当"],
        then: &["那么"],
        and: &["而且", "并且", "同时"],
        but: &["但是"],
    },
    Dialect {
        code: "zh-TW",
        feature: &["功能"],
        rule: &["規則"],
        background: &["背景"],
        scenario: &["場景", "劇本"],
        scenario_outline: &["場景大綱", "劇本大綱"],
        examples: &["例子"],
        given: &["假設"],
        when: &["當"],
        then: &["那麼"],
        and: &["而且", "並且", "同時"],
        but: &["但是"],
    },
    Dialect {
        code: "ko",
        feature: &["기능"],
        rule: &["규칙"],
        background: &["배경"],
        scenario: &["시나리오"],
        scenario_outline: &["시나리오 개요"],
        examples: &["예"],
        given: &["조건", "먼저"],
        when: &["만일", "만약"],
        then: &["그러면"],
        and: &["그리고"],
        but: &["하지만", "단"],
    },
    Dialect {
        code: "it",
        feature: &["Funzionalità", "Esigenza di business", "Abilità"],
        rule: &["Regola"],
        background: &["Contesto"],
        scenario: &["Esempio", "Scenario"],
        scenario_outline: &["Schema dello scenario"],
        examples: &["Esempi"],
        given: &["Dato ", "Data ", "Dati ", "Date "],
        when: &["Quando "],
        then: &["Allora "],
        and: &["E "],
        but: &["Ma "],
    },
    Dialect {
        code: "ru",
        feature: &["Функция", "Функциональность", "Функционал", "Свойство"],
        rule: &["Правило"],
        background: &["Предыстория", "Контекст"],
        scenario: &["Пример", "Сценарий"],
        scenario_outline: &["Структура сценария"],
        examples: &["Примеры"],
        given: &["Допустим ", "Дано ", "Пусть "],
        when: &["Если ", "Когда "],
        then: &["То ", "Затем ", "Тогда "],
        and: &["И ", "К тому же ", "Также "],
        but: &["Но ", "А ", "Иначе "],
    },
];

pub fn dialect(code: &str) -> Option<&'static Dialect> {
    let norm = code.trim().to_lowercase();
    DIALECTS.iter().find(|d| d.code.to_lowercase() == norm).or_else(|| {
        if norm.starts_with("en") {
            Some(&DIALECTS[0])
        } else if norm.starts_with("ja") {
            Some(&DIALECTS[1])
        } else {
            None
        }
    })
}

pub fn default_dialect(lang: Lang) -> &'static Dialect {
    match lang {
        Lang::Ja => &DIALECTS[1],
        Lang::En => &DIALECTS[0],
    }
}

// ---- MDG (Markdown with Gherkin) helpers --------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MdgHeading {
    Feature,
    Rule,
    Background,
    Scenario,
    ScenarioOutline,
    Examples,
}

/// Match a Markdown heading as a Gherkin MDG construct (`# Feature: ...`,
/// `## Rule: ...`, `### Background:`, `### Scenario Outline: ...`,
/// `#### Examples: ...`, in English or Japanese, with optional leading emoji).
pub fn match_mdg_heading(title: &str) -> Option<(MdgHeading, String)> {
    // Strip optional leading emoji / non-alphanumeric symbol prefix (as in
    // cucumber/gherkin's GherkinInMarkdownTokenMatcher: `# 🥷 Feature: ...`).
    let t = title.trim();
    let t = strip_leading_emoji(t);
    let (head, rest) = split_colon(t)?;
    let head_trim = head.trim();
    let head_lower = head_trim.to_lowercase();
    let rest = rest.trim().to_string();

    for d in [&DIALECTS[0], &DIALECTS[1]] {
        if d.scenario_outline.iter().any(|k| k.to_lowercase() == head_lower) {
            return Some((MdgHeading::ScenarioOutline, rest));
        }
        if d.examples.iter().any(|k| k.to_lowercase() == head_lower) {
            // Note: in Japanese `例` appears in both scenario & examples; prefer
            // Examples for `例:` / `サンプル:` when used as a heading under outline,
            // or let caller disambiguate. We return Examples for `Examples`/`Scenarios`/`例`/`サンプル`.
            return Some((MdgHeading::Examples, rest));
        }
        if d.scenario.iter().any(|k| k.to_lowercase() == head_lower) {
            return Some((MdgHeading::Scenario, rest));
        }
        if d.background.iter().any(|k| k.to_lowercase() == head_lower) {
            return Some((MdgHeading::Background, rest));
        }
        if d.rule.iter().any(|k| k.to_lowercase() == head_lower) {
            return Some((MdgHeading::Rule, rest));
        }
        if d.feature.iter().any(|k| k.to_lowercase() == head_lower) {
            return Some((MdgHeading::Feature, rest));
        }
    }
    None
}

fn strip_leading_emoji(s: &str) -> &str {
    let mut idx = 0;
    for (i, c) in s.char_indices() {
        if c.is_alphabetic() || c.is_ascii_alphanumeric() {
            idx = i;
            break;
        }
        if c == ':' || c == '：' {
            return s;
        }
        idx = i + c.len_utf8();
    }
    &s[idx..]
}

fn split_colon(s: &str) -> Option<(&str, &str)> {
    let (i, c) = s.char_indices().find(|&(_, c)| c == ':' || c == '：')?;
    Some((&s[..i], &s[i + c.len_utf8()..]))
}

/// Parse an MDG tag paragraph: `` `@smoke` `@negative` `` or `@smoke @negative`.
/// Returns `Some(tags)` only if EVERY non-whitespace token is a `@tag`.
pub fn parse_mdg_tags(inl: &Inlines) -> Option<Vec<String>> {
    let mut tags = Vec::new();
    let mut has_any = false;
    for sp in &inl.spans {
        let t = sp.text.trim();
        if t.is_empty() {
            continue;
        }
        for tok in t.split_whitespace() {
            if tok.starts_with('@') && tok.len() >= 2 {
                has_any = true;
                tags.push(tok.to_string());
            } else {
                return None;
            }
        }
    }
    has_any.then_some(tags)
}

/// Validate a Gherkin tag string (starts with `@`, no internal whitespace or
/// extra `@`).
pub fn is_valid_tag(tag: &str) -> bool {
    let Some(rest) = tag.strip_prefix('@') else {
        return false;
    };
    !rest.is_empty() && !rest.contains('@') && !rest.chars().any(char::is_whitespace)
}

// ---- Full Gherkin Parser (`.feature` files and ```gherkin blocks) --------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StepKind {
    Given,
    When,
    Then,
    And,
}

#[derive(Debug, Default)]
pub struct ParsedGherkin {
    pub feature_name: Option<String>,
    pub feature_tags: Vec<String>,
    pub language: Option<String>,
    pub backgrounds: Vec<Background>,
    pub scenarios: Vec<Scenario>,
    pub diags: Vec<Diagnostic>,
}

fn match_block_keyword<'a>(line: &'a str, keywords: &[&str]) -> Option<&'a str> {
    for kw in keywords {
        if let Some(after) = line.strip_prefix(kw) {
            let after_trim = after.trim_start();
            if let Some(rest) = after_trim.strip_prefix(':').or_else(|| after_trim.strip_prefix('：')) {
                return Some(rest.trim());
            }
        }
    }
    None
}

fn match_step_keyword<'a>(line: &'a str, d: &Dialect) -> Option<(StepKind, &'a str)> {
    // Also accept `* ` (Gherkin bullet step) and English fallback when in another dialect.
    if let Some(rest) = line.strip_prefix("* ") {
        return Some((StepKind::And, rest.trim()));
    }
    let dialects: [&Dialect; 2] = [d, &DIALECTS[0]];
    for dia in dialects {
        for (kind, kws) in [
            (StepKind::Given, dia.given),
            (StepKind::When, dia.when),
            (StepKind::Then, dia.then),
            (StepKind::And, dia.and),
            (StepKind::And, dia.but),
        ] {
            for kw in kws {
                if let Some(rest) = line.strip_prefix(kw) {
                    // For CJK keywords without trailing space (e.g. `前提`), allow
                    // optional colon or space right after the keyword.
                    let rest = if kw.ends_with(' ') {
                        rest.trim()
                    } else {
                        rest.trim_start_matches([':', '：', ' ', '\t']).trim()
                    };
                    if !rest.is_empty() {
                        return Some((kind, rest));
                    }
                }
            }
        }
    }
    None
}

/// Unescape a Gherkin pipe-table cell (`\|` → `|`, `\n` → newline, `\\` → `\`).
pub fn parse_table_row(line: &str) -> Option<Vec<String>> {
    let t = line.trim();
    if !t.starts_with('|') || !t.ends_with('|') || t.len() < 2 {
        return None;
    }
    let inner = &t[1..t.len() - 1];
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek().copied() {
                Some('|') => {
                    chars.next();
                    cur.push('|');
                }
                Some('n') => {
                    chars.next();
                    cur.push('\n');
                }
                Some('\\') => {
                    chars.next();
                    cur.push('\\');
                }
                _ => cur.push('\\'),
            }
        } else if c == '|' {
            cells.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    cells.push(cur.trim().to_string());
    Some(cells)
}

fn dedent_docstring(lines: &[String], indent: usize) -> String {
    lines
        .iter()
        .map(|l| {
            let mut stripped = 0;
            let mut idx = 0;
            for (i, c) in l.char_indices() {
                if stripped >= indent {
                    break;
                }
                if c == ' ' || c == '\t' {
                    stripped += 1;
                    idx = i + c.len_utf8();
                } else {
                    break;
                }
            }
            &l[idx..]
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Parse a Gherkin text block (either a `.feature` file or a ```` ```gherkin ```` fence).
pub fn parse_gherkin(text: &str, start_line: usize, default_lang: Lang, req: Option<String>) -> ParsedGherkin {
    let mut out = ParsedGherkin::default();
    let mut active_dialect = default_dialect(default_lang);
    let mut seen_non_comment = false;

    let mut feature_tags: Vec<String> = Vec::new();
    let mut rule_tags: Vec<String> = Vec::new();
    let mut current_rule: Option<String> = None;
    let mut pending_tags: Vec<String> = Vec::new();

    #[derive(PartialEq)]
    enum Container {
        None,
        Background(usize),
        Scenario(usize),
        Examples(usize, usize), // (scenario_idx, example_table_idx)
    }

    let mut container = Container::None;
    let mut seen_scenario_in_scope = false;
    let mut last_step_kind = StepKind::Given;
    let mut in_docstring: Option<(&'static str, usize, usize, Option<String>, Vec<String>)> = None; // (delim, start_line, indent, media_type, lines)
    let mut active_datatable: Option<(usize, usize)> = None; // (scenario_idx, dt_idx)

    let lines: Vec<&str> = text.lines().collect();
    for (idx, raw) in lines.iter().enumerate() {
        let line_no = start_line + idx;
        let trimmed = raw.trim();

        // Inside a DocString block.
        if let Some((delim, ds_line, indent, ref media_type, ref mut buf)) = in_docstring {
            if trimmed == delim {
                let content = dedent_docstring(buf, indent);
                if let Container::Scenario(si) = container {
                    let s = &mut out.scenarios[si];
                    let step_index = s.step_count().saturating_sub(1);
                    s.doc_strings.push(StepDocString {
                        step_index,
                        line: ds_line,
                        media_type: media_type.clone(),
                        content,
                    });
                }
                in_docstring = None;
            } else {
                buf.push((*raw).to_string());
            }
            continue;
        }

        if trimmed.is_empty() {
            active_datatable = None;
            continue;
        }

        // Comments and `# language: xx` header.
        if let Some(comment) = trimmed.strip_prefix('#') {
            if !seen_non_comment {
                let c = comment.trim();
                if let Some(lang_val) = c.strip_prefix("language:").or_else(|| c.strip_prefix("language :")) {
                    let code = lang_val.trim();
                    if let Some(d) = dialect(code) {
                        active_dialect = d;
                        out.language = Some(d.code.to_string());
                    } else {
                        out.diags.push(
                            Diagnostic::error(
                                "RB0808",
                                line_no,
                                format!(
                                    "{} `{code}`",
                                    default_lang.t("unknown Gherkin language dialect:", "不明な Gherkin 言語方言です:")
                                ),
                            )
                            .req(req.as_deref())
                            .help(default_lang.t(
                                "supported dialects: en, ja, fr, de, es, pt, zh-CN, zh-TW, ko, it, ru",
                                "対応する言語方言: en, ja, fr, de, es, pt, zh-CN, zh-TW, ko, it, ru",
                            )),
                        );
                    }
                }
            }
            continue;
        }
        seen_non_comment = true;

        // DocString opening (`"""` or ```` ``` ````).
        if trimmed.starts_with("\"\"\"") || trimmed.starts_with("```") {
            active_datatable = None;
            let delim = if trimmed.starts_with("\"\"\"") { "\"\"\"" } else { "```" };
            let media = trimmed[3..].trim();
            let media_type = (!media.is_empty()).then(|| media.to_string());
            let indent = raw.chars().take_while(|c| *c == ' ' || *c == '\t').count();
            in_docstring = Some((delim, line_no, indent, media_type, Vec::new()));
            continue;
        }

        // Tag line (`@tag1 @tag2`).
        if trimmed.starts_with('@') {
            active_datatable = None;
            for tok in trimmed.split_whitespace() {
                if !is_valid_tag(tok) {
                    out.diags.push(
                        Diagnostic::warning(
                            "RB0805",
                            line_no,
                            format!("{} `{tok}`", default_lang.t("malformed Gherkin tag:", "不正な Gherkin タグです:")),
                        )
                        .req(req.as_deref())
                        .help(default_lang.t(
                            "tags must start with `@` and contain no whitespace or extra `@`",
                            "タグは `@` で始まり、空白や余分な `@` を含めないでください",
                        )),
                    );
                } else {
                    pending_tags.push(tok.to_string());
                }
            }
            continue;
        }

        // Table row (`| a | b |`).
        if trimmed.starts_with('|') {
            if let Some(cells) = parse_table_row(trimmed) {
                match container {
                    Container::Examples(si, ei) => {
                        let ex = &mut out.scenarios[si].examples[ei];
                        if ex.headers.is_empty() {
                            ex.headers = cells;
                        } else {
                            if cells.len() != ex.headers.len() {
                                out.diags.push(
                                    Diagnostic::error(
                                        "RB0808",
                                        line_no,
                                        format!(
                                            "{} ({} ≠ {})",
                                            default_lang.t("Examples row column count does not match header", "Examples の列数がヘッダと一致しません"),
                                            cells.len(),
                                            ex.headers.len()
                                        ),
                                    )
                                    .req(req.as_deref())
                                    .related(ex.line, default_lang.t("Examples table starts here", "Examples 表の開始")),
                                );
                            }
                            ex.rows.push(ExampleRow { line: line_no, cells });
                        }
                    }
                    Container::Scenario(si) => {
                        let s = &mut out.scenarios[si];
                        if let Some((dsi, dti)) = active_datatable.filter(|(x, _)| *x == si) {
                            let dt = &mut out.scenarios[dsi].data_tables[dti];
                            if let Some(first) = dt.rows.first() {
                                if cells.len() != first.len() {
                                    out.diags.push(
                                        Diagnostic::error(
                                            "RB0808",
                                            line_no,
                                            format!(
                                                "{} ({} ≠ {})",
                                                default_lang.t("DataTable row column count does not match header", "DataTable の列数がヘッダと一致しません"),
                                                cells.len(),
                                                first.len()
                                            ),
                                        )
                                        .req(req.as_deref())
                                        .related(dt.line, default_lang.t("DataTable starts here", "DataTable の開始")),
                                    );
                                }
                            }
                            dt.rows.push(cells);
                        } else if s.step_count() > 0 {
                            let step_index = s.step_count() - 1;
                            let dti = s.data_tables.len();
                            s.data_tables.push(StepDataTable {
                                step_index,
                                line: line_no,
                                rows: vec![cells],
                            });
                            active_datatable = Some((si, dti));
                        }
                    }
                    _ => {
                        out.diags.push(
                            Diagnostic::error(
                                "RB0808",
                                line_no,
                                default_lang.t(
                                    "unexpected table row outside a step or Examples block",
                                    "ステップまたは Examples の外に表の行があります",
                                ),
                            )
                            .req(req.as_deref()),
                        );
                    }
                }
                continue;
            }
        }

        active_datatable = None;

        // Check structural keywords against active dialect + English fallback.
        let check_kw = |get: fn(&Dialect) -> &'static [&'static str]| -> Option<&str> {
            match_block_keyword(trimmed, get(active_dialect)).or_else(|| {
                if active_dialect.code != "en" {
                    match_block_keyword(trimmed, get(&DIALECTS[0]))
                } else {
                    None
                }
            })
        };

        if let Some(name) = check_kw(|d| d.feature) {
            out.feature_name = Some(name.to_string()).filter(|s| !s.is_empty());
            feature_tags = std::mem::take(&mut pending_tags);
            out.feature_tags = feature_tags.clone();
            current_rule = None;
            rule_tags.clear();
            seen_scenario_in_scope = false;
            container = Container::None;
            continue;
        }
        if let Some(name) = check_kw(|d| d.rule) {
            current_rule = Some(name.to_string()).filter(|s| !s.is_empty());
            rule_tags = std::mem::take(&mut pending_tags);
            seen_scenario_in_scope = false;
            container = Container::None;
            continue;
        }
        if let Some(name) = check_kw(|d| d.background) {
            pending_tags.clear();
            if seen_scenario_in_scope {
                out.diags.push(
                    Diagnostic::error(
                        "RB0808",
                        line_no,
                        default_lang.t(
                            "Background must appear before any Scenario in the same Feature or Rule",
                            "Background（背景）は同じ Feature / Rule の最初のシナリオより前に書かなければなりません",
                        ),
                    )
                    .req(req.as_deref()),
                );
            }
            let bi = out.backgrounds.len();
            out.backgrounds.push(Background {
                name: Some(name.to_string()).filter(|s| !s.is_empty()),
                rule: current_rule.clone(),
                line: line_no,
                steps: Vec::new(),
            });
            container = Container::Background(bi);
            last_step_kind = StepKind::Given;
            continue;
        }
        if let Some(name) = check_kw(|d| d.scenario_outline) {
            let mut tags = feature_tags.clone();
            tags.extend(rule_tags.iter().cloned());
            tags.extend(std::mem::take(&mut pending_tags));
            dedup_preserve(&mut tags);
            let si = out.scenarios.len();
            out.scenarios.push(Scenario {
                name: Some(name.to_string()).filter(|s| !s.is_empty()),
                line: line_no,
                requirement: req.clone(),
                outline: true,
                rule: current_rule.clone(),
                tags,
                given: Vec::new(),
                when: Vec::new(),
                then: Vec::new(),
                examples: Vec::new(),
                data_tables: Vec::new(),
                doc_strings: Vec::new(),
            });
            seen_scenario_in_scope = true;
            container = Container::Scenario(si);
            last_step_kind = StepKind::Given;
            continue;
        }
        // In Japanese, `例:` / `サンプル:` is used for Examples inside a Scenario Outline,
        // and as Scenario outside one. Check Examples first when inside an outline!
        let in_outline = match container {
            Container::Scenario(si) | Container::Examples(si, _) => out.scenarios[si].outline,
            _ => false,
        };
        if in_outline {
            if let Some(name) = check_kw(|d| d.examples) {
                let si = match container {
                    Container::Scenario(si) | Container::Examples(si, _) => si,
                    _ => unreachable!(),
                };
                let ei = out.scenarios[si].examples.len();
                out.scenarios[si].examples.push(ExampleTable {
                    name: Some(name.to_string()).filter(|s| !s.is_empty()),
                    line: line_no,
                    tags: std::mem::take(&mut pending_tags),
                    headers: Vec::new(),
                    rows: Vec::new(),
                });
                container = Container::Examples(si, ei);
                continue;
            }
        } else if check_kw(|d| {
            // Only flag explicit Examples/Scenarios (not ambiguous Japanese `例:` outside outline).
            if d.code == "ja" {
                &[]
            } else {
                d.examples
            }
        })
        .is_some()
        {
            out.diags.push(
                Diagnostic::error(
                    "RB0808",
                    line_no,
                    default_lang.t(
                        "`Examples:` can only be used inside a `Scenario Outline:`",
                        "`Examples:` は `Scenario Outline:`（シナリオアウトライン）の中でのみ使えます",
                    ),
                )
                .req(req.as_deref()),
            );
            pending_tags.clear();
            continue;
        }
        if let Some(name) = check_kw(|d| d.scenario) {
            let mut tags = feature_tags.clone();
            tags.extend(rule_tags.iter().cloned());
            tags.extend(std::mem::take(&mut pending_tags));
            dedup_preserve(&mut tags);
            let si = out.scenarios.len();
            out.scenarios.push(Scenario {
                name: Some(name.to_string()).filter(|s| !s.is_empty()),
                line: line_no,
                requirement: req.clone(),
                outline: false,
                rule: current_rule.clone(),
                tags,
                given: Vec::new(),
                when: Vec::new(),
                then: Vec::new(),
                examples: Vec::new(),
                data_tables: Vec::new(),
                doc_strings: Vec::new(),
            });
            seen_scenario_in_scope = true;
            container = Container::Scenario(si);
            last_step_kind = StepKind::Given;
            continue;
        }

        // Step lines (`Given`, `When`, `Then`, `And`, `But`, `*`).
        if let Some((kind, body)) = match_step_keyword(trimmed, active_dialect) {
            match container {
                Container::Background(bi) => {
                    out.backgrounds[bi].steps.push(body.to_string());
                }
                Container::Scenario(si) => {
                    let s = &mut out.scenarios[si];
                    let effective = if kind == StepKind::And { last_step_kind } else { kind };
                    last_step_kind = effective;
                    match effective {
                        StepKind::Given | StepKind::And => s.given.push(body.to_string()),
                        StepKind::When => s.when.push(body.to_string()),
                        StepKind::Then => s.then.push(body.to_string()),
                    }
                }
                Container::None | Container::Examples(..) => {
                    // Bare step without a preceding Scenario: open an implicit scenario.
                    let mut tags = feature_tags.clone();
                    tags.extend(rule_tags.iter().cloned());
                    tags.extend(std::mem::take(&mut pending_tags));
                    dedup_preserve(&mut tags);
                    let si = out.scenarios.len();
                    let mut sc = Scenario {
                        name: None,
                        line: line_no,
                        requirement: req.clone(),
                        outline: false,
                        rule: current_rule.clone(),
                        tags,
                        given: Vec::new(),
                        when: Vec::new(),
                        then: Vec::new(),
                        examples: Vec::new(),
                        data_tables: Vec::new(),
                        doc_strings: Vec::new(),
                    };
                    let effective = if kind == StepKind::And { StepKind::Given } else { kind };
                    last_step_kind = effective;
                    match effective {
                        StepKind::Given | StepKind::And => sc.given.push(body.to_string()),
                        StepKind::When => sc.when.push(body.to_string()),
                        StepKind::Then => sc.then.push(body.to_string()),
                    }
                    out.scenarios.push(sc);
                    seen_scenario_in_scope = true;
                    container = Container::Scenario(si);
                }
            }
            continue;
        }
    }

    if let Some((delim, ds_line, _, _, _)) = in_docstring {
        out.diags.push(
            Diagnostic::error(
                "RB0808",
                ds_line,
                format!(
                    "{} `{delim}`",
                    default_lang.t("unclosed Gherkin DocString:", "閉じられていない Gherkin DocString があります:")
                ),
            )
            .req(req.as_deref()),
        );
    }

    out
}

pub fn dedup_preserve(v: &mut Vec<String>) {
    let mut seen = Vec::new();
    v.retain(|x| {
        if seen.contains(x) {
            false
        } else {
            seen.push(x.clone());
            true
        }
    });
}

// ---- Placeholder extraction (`<param>`) ---------------------------------

/// Extract `<placeholder>` names from a Gherkin template string.
/// Matches identifiers/labels inside angle brackets without spaces at the edges.
pub fn placeholders(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(rel_end) = text[i + 1..].find('>') {
                let inner = &text[i + 1..i + 1 + rel_end];
                if !inner.is_empty()
                    && inner.len() <= 64
                    && !inner.contains('<')
                    && !inner.contains('\n')
                    && inner == inner.trim()
                    && !inner.starts_with('/')
                    && !inner.starts_with('!')
                    && !inner.starts_with('=')
                {
                    let name = inner.to_string();
                    if !out.contains(&name) {
                        out.push(name);
                    }
                    i += rel_end + 2;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

pub fn substitute_placeholders(text: &str, headers: &[String], cells: &[String]) -> String {
    let mut out = text.to_string();
    for (h, c) in headers.iter().zip(cells.iter()) {
        let needle = format!("<{h}>");
        if out.contains(&needle) {
            out = out.replace(&needle, c);
        }
    }
    out
}

// ---- Tag Expressions (`@cucumber/tag-expressions`) ----------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagExpr {
    Tag(String),
    Not(Box<TagExpr>),
    And(Box<TagExpr>, Box<TagExpr>),
    Or(Box<TagExpr>, Box<TagExpr>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    LParen,
    RParen,
    And,
    Or,
    Not,
    Tag(String),
}

fn tokenize_tag_expr(input: &str) -> Result<Vec<Tok>, String> {
    let mut toks = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        if c == '(' {
            chars.next();
            toks.push(Tok::LParen);
            continue;
        }
        if c == ')' {
            chars.next();
            toks.push(Tok::RParen);
            continue;
        }
        let mut word = String::new();
        while let Some(&ch) = chars.peek() {
            if ch.is_whitespace() || ch == '(' || ch == ')' {
                break;
            }
            word.push(ch);
            chars.next();
        }
        match word.to_lowercase().as_str() {
            "and" => toks.push(Tok::And),
            "or" => toks.push(Tok::Or),
            "not" => toks.push(Tok::Not),
            _ => {
                let tag = if word.starts_with('@') { word } else { format!("@{word}") };
                toks.push(Tok::Tag(tag));
            }
        }
    }
    Ok(toks)
}

struct TagParser {
    toks: Vec<Tok>,
    pos: usize,
}

impl TagParser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned()?;
        self.pos += 1;
        Some(t)
    }

    fn parse_or(&mut self) -> Result<TagExpr, String> {
        let mut left = self.parse_and()?;
        while matches!(self.peek(), Some(Tok::Or)) {
            self.next();
            let right = self.parse_and()?;
            left = TagExpr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<TagExpr, String> {
        let mut left = self.parse_not()?;
        while matches!(self.peek(), Some(Tok::And)) {
            self.next();
            let right = self.parse_not()?;
            left = TagExpr::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_not(&mut self) -> Result<TagExpr, String> {
        if matches!(self.peek(), Some(Tok::Not)) {
            self.next();
            let inner = self.parse_not()?;
            return Ok(TagExpr::Not(Box::new(inner)));
        }
        self.parse_atom()
    }

    fn parse_atom(&mut self) -> Result<TagExpr, String> {
        match self.next() {
            Some(Tok::LParen) => {
                let expr = self.parse_or()?;
                match self.next() {
                    Some(Tok::RParen) => Ok(expr),
                    _ => Err("tag expression: missing closing `)`".to_string()),
                }
            }
            Some(Tok::Tag(t)) => Ok(TagExpr::Tag(t)),
            Some(other) => Err(format!("tag expression: unexpected token `{other:?}`")),
            None => Err("tag expression: unexpected end of input".to_string()),
        }
    }
}

impl TagExpr {
    pub fn parse(input: &str) -> Result<Self, String> {
        let toks = tokenize_tag_expr(input)?;
        if toks.is_empty() {
            return Err("tag expression cannot be empty".to_string());
        }
        let mut p = TagParser { toks, pos: 0 };
        let expr = p.parse_or()?;
        if p.pos < p.toks.len() {
            return Err(format!("tag expression: unexpected trailing token `{:?}`", p.toks[p.pos]));
        }
        Ok(expr)
    }

    pub fn matches(&self, tags: &[String]) -> bool {
        match self {
            TagExpr::Tag(t) => tags.iter().any(|x| x.eq_ignore_ascii_case(t)),
            TagExpr::Not(e) => !e.matches(tags),
            TagExpr::And(a, b) => a.matches(tags) && b.matches(tags),
            TagExpr::Or(a, b) => a.matches(tags) || b.matches(tags),
        }
    }
}

// ---- Pickle Compiler (modeled on cucumber/gherkin's Compiler) -----------

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PickleArgument {
    DataTable {
        rows: Vec<Vec<String>>,
    },
    DocString {
        #[serde(skip_serializing_if = "Option::is_none")]
        media_type: Option<String>,
        content: String,
    },
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct PickleStep {
    pub id: String,
    pub kind: &'static str,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub argument: Option<PickleArgument>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Pickle {
    pub id: String,
    pub name: String,
    pub language: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    pub line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example_line: Option<usize>,
    pub steps: Vec<PickleStep>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PickleSet {
    pub schema: &'static str,
    pub uri: String,
    pub language: String,
    pub pickles: Vec<Pickle>,
}

fn det_id(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update(b"\x1f");
    }
    let hex = format!("{:x}", h.finalize());
    hex[..12].to_string()
}

pub fn scenario_tags(s: &Scenario, extra: &[String]) -> Vec<String> {
    let mut tags = Vec::new();
    if let Some(r) = &s.requirement {
        tags.push(format!("@{r}"));
    }
    tags.extend(s.tags.iter().cloned());
    tags.extend(extra.iter().cloned());
    dedup_preserve(&mut tags);
    tags
}

/// Compile every scenario in `spec` into flat, executable Cucumber Pickles,
/// inheriting `Background` steps, merging tags, and expanding every
/// `Scenario Outline` × `Examples` row. Optionally filters with `tag_filter`.
pub fn compile_pickles(spec: &Spec, tag_filter: Option<&TagExpr>) -> PickleSet {
    let language = match spec.meta.lang {
        Lang::Ja => "ja".to_string(),
        Lang::En => "en".to_string(),
    };
    let uri = spec.source.path.clone();
    let mut pickles = Vec::new();

    for (si, s) in spec.scenarios.iter().enumerate() {
        let base_name = s.name.clone().unwrap_or_else(|| match &s.requirement {
            Some(r) => format!("{r} #{}", si + 1),
            None => format!("#{}", si + 1),
        });

        // Gather applicable backgrounds: feature-level (rule == None) + matching rule.
        let mut bg_steps: Vec<String> = Vec::new();
        for bg in &spec.backgrounds {
            if bg.rule.is_none() || (bg.rule.is_some() && bg.rule == s.rule) {
                bg_steps.extend(bg.steps.iter().cloned());
            }
        }

        let build_steps = |headers: &[String], cells: &[String], pid: &str| -> Vec<PickleStep> {
            let mut steps = Vec::new();
            for (k, text) in bg_steps.iter().enumerate() {
                steps.push(PickleStep {
                    id: det_id(&[pid, "bg", &k.to_string(), text]),
                    kind: "Context",
                    text: text.clone(),
                    argument: None,
                });
            }
            let raw_steps: Vec<(&'static str, &String)> = s
                .given
                .iter()
                .map(|x| ("Context", x))
                .chain(s.when.iter().map(|x| ("Action", x)))
                .chain(s.then.iter().map(|x| ("Outcome", x)))
                .collect();
            for (idx, (kind, raw_text)) in raw_steps.into_iter().enumerate() {
                let text = if headers.is_empty() {
                    raw_text.clone()
                } else {
                    substitute_placeholders(raw_text, headers, cells)
                };
                let argument = if let Some(dt) = s.data_tables.iter().find(|d| d.step_index == idx) {
                    let rows = dt
                        .rows
                        .iter()
                        .map(|r| {
                            r.iter()
                                .map(|c| {
                                    if headers.is_empty() {
                                        c.clone()
                                    } else {
                                        substitute_placeholders(c, headers, cells)
                                    }
                                })
                                .collect()
                        })
                        .collect();
                    Some(PickleArgument::DataTable { rows })
                } else if let Some(ds) = s.doc_strings.iter().find(|d| d.step_index == idx) {
                    let content = if headers.is_empty() {
                        ds.content.clone()
                    } else {
                        substitute_placeholders(&ds.content, headers, cells)
                    };
                    Some(PickleArgument::DocString {
                        media_type: ds.media_type.clone(),
                        content,
                    })
                } else {
                    None
                };
                steps.push(PickleStep {
                    id: det_id(&[pid, "st", &idx.to_string(), &text]),
                    kind,
                    text,
                    argument,
                });
            }
            steps
        };

        if s.outline && !s.examples.is_empty() {
            for ex in &s.examples {
                for row in &ex.rows {
                    let tags = scenario_tags(s, &ex.tags);
                    if let Some(tf) = tag_filter {
                        if !tf.matches(&tags) {
                            continue;
                        }
                    }
                    let name = substitute_placeholders(&base_name, &ex.headers, &row.cells);
                    let pid = det_id(&[&uri, &name, &s.line.to_string(), &row.line.to_string()]);
                    let steps = build_steps(&ex.headers, &row.cells, &pid);
                    pickles.push(Pickle {
                        id: pid,
                        name,
                        language: language.clone(),
                        tags,
                        requirement: s.requirement.clone(),
                        rule: s.rule.clone(),
                        line: s.line,
                        example_line: Some(row.line),
                        steps,
                    });
                }
            }
        } else {
            let tags = scenario_tags(s, &[]);
            if let Some(tf) = tag_filter {
                if !tf.matches(&tags) {
                    continue;
                }
            }
            let pid = det_id(&[&uri, &base_name, &s.line.to_string()]);
            let steps = build_steps(&[], &[], &pid);
            pickles.push(Pickle {
                id: pid,
                name: base_name,
                language: language.clone(),
                tags,
                requirement: s.requirement.clone(),
                rule: s.rule.clone(),
                line: s.line,
                example_line: None,
                steps,
            });
        }
    }

    PickleSet {
        schema: PICKLES_SCHEMA,
        uri,
        language,
        pickles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_gherkin_with_outline_rule_background_datatable_docstring() {
        let g = r#"
@billing
Feature: Discounts

  Background:
    Given the catalog is loaded

  @promo
  Rule: Plan discounts
    @smoke
    Scenario Outline: Fee for <plan>
      Given a merchant on <plan>
      When charging <amount> yen with payload:
        """json
        {"plan": "<plan>", "amount": <amount>}
        """
      Then the fee is <fee> yen

      @positive
      Examples: Standard tiers
        | plan | amount | fee |
        | Free | 500    | 0   |
        | Free | 1000   | 50  |
"#;
        let p = parse_gherkin(g, 1, Lang::En, Some("FEE-001".into()));
        assert!(p.diags.is_empty(), "{:?}", p.diags);
        assert_eq!(p.backgrounds.len(), 1);
        assert_eq!(p.backgrounds[0].steps, vec!["the catalog is loaded"]);
        assert_eq!(p.scenarios.len(), 1);
        let sc = &p.scenarios[0];
        assert!(sc.outline);
        assert_eq!(sc.rule.as_deref(), Some("Plan discounts"));
        assert_eq!(sc.tags, vec!["@billing", "@promo", "@smoke"]);
        assert_eq!(sc.doc_strings.len(), 1);
        assert_eq!(sc.doc_strings[0].media_type.as_deref(), Some("json"));
        assert_eq!(sc.examples.len(), 1);
        assert_eq!(sc.examples[0].tags, vec!["@positive"]);
        assert_eq!(sc.examples[0].headers, vec!["plan", "amount", "fee"]);
        assert_eq!(sc.examples[0].rows.len(), 2);
    }

    #[test]
    fn parses_japanese_dialect_and_detects_syntax_errors() {
        let g = r#"# language: ja
機能: 決済
  背景:
    前提 加盟店が登録済みである
  シナリオアウトライン: 手数料の計算
    前提 プランが <プラン> である
    もし <金額> 円を決済する
    ならば 手数料は <手数料> 円になる
    例:
      | プラン | 金額 | 手数料 |
      | 無料   | 500  | 0      |
"#;
        let p = parse_gherkin(g, 1, Lang::Ja, None);
        assert!(p.diags.is_empty(), "{:?}", p.diags);
        assert_eq!(p.language.as_deref(), Some("ja"));
        assert_eq!(p.scenarios[0].examples[0].rows.len(), 1);

        let bad = "# language: klingon\nFeature: X\n";
        let pb = parse_gherkin(bad, 1, Lang::En, None);
        assert!(pb.diags.iter().any(|d| d.code == "RB0808"));
    }

    #[test]
    fn tag_expressions_evaluate_correctly() {
        let expr = TagExpr::parse("(@smoke or @regression) and not @wip").unwrap();
        assert!(expr.matches(&["@smoke".into()]));
        assert!(expr.matches(&["@regression".into(), "@fast".into()]));
        assert!(!expr.matches(&["@smoke".into(), "@wip".into()]));
        assert!(!expr.matches(&["@slow".into()]));
        assert!(TagExpr::parse("(@smoke").is_err());
    }

    #[test]
    fn mdg_heading_and_placeholders() {
        assert_eq!(match_mdg_heading("🥷 Feature: Checkout"), Some((MdgHeading::Feature, "Checkout".into())));
        assert_eq!(match_mdg_heading("Rule: Fees"), Some((MdgHeading::Rule, "Fees".into())));
        assert_eq!(
            match_mdg_heading("シナリオアウトライン: 手数料"),
            Some((MdgHeading::ScenarioOutline, "手数料".into()))
        );
        assert_eq!(placeholders("Fee for <plan> and <amount> (x < 10)"), vec!["plan", "amount"]);
    }
}
