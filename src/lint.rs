//! Logic and language rules over the extracted spec. Every rule is a pure
//! function of the Markdown: the same input always gives the same findings.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::diag::{Diagnostic, Lang, Severity};
use crate::extract::{self, constraint, prose};
use crate::ir::*;
use crate::lexicon::{self, Strength, Weasel};
use crate::markdown::{Block, Document};
use crate::source::SourceFile;
use crate::text;

pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

pub fn suggest<'a>(word: &str, cands: &[&'a str]) -> Option<&'a str> {
    let w = word.to_lowercase();
    cands
        .iter()
        .map(|c| (edit_distance(&w, &c.to_lowercase()), *c))
        .filter(|(d, c)| *d > 0 && *d <= (c.chars().count().max(2) / 3).max(1))
        .min()
        .map(|(_, c)| c)
}

pub struct Ctx<'a> {
    pub src: &'a SourceFile,
    pub doc: &'a Document,
    pub spec: &'a Spec,
    pub lang: Lang,
    pub req_lines: &'a HashMap<usize, Vec<usize>>,
}

/// Locate `needle` on one of `lines`, advancing a per-line cursor so repeated
/// words map to successive occurrences.
struct Finder<'a> {
    src: &'a SourceFile,
    cursor: HashMap<(usize, String), usize>,
}

impl<'a> Finder<'a> {
    fn find(&mut self, lines: &[usize], needle: &str) -> Option<(usize, usize, usize)> {
        for &l in lines {
            let key = (l, needle.to_string());
            let from = *self.cursor.get(&key).unwrap_or(&1);
            if let Some((c, e)) = self.src.find_on_line(l, needle, from) {
                self.cursor.insert(key, e);
                return Some((l, c, e));
            }
        }
        None
    }
}

fn weasel_message(lang: Lang, k: Weasel, w: &str) -> (String, &'static str, &'static str) {
    match k {
        Weasel::Vague => (
            format!("{} `{w}`", lang.t("vague term has no pass/fail criterion:", "曖昧な語で合否を判定できません:")),
            "vague",
            "Replace it with a measurable condition: a number, a unit, a bound (e.g. `within 3 retries, 1 s apart`).",
        ),
        Weasel::Loophole => (
            format!(
                "{} `{w}`",
                lang.t("escape clause makes the requirement optional:", "逃げ道になる表現で要件が任意になっています:")
            ),
            "loophole",
            "State the exceptions explicitly, or remove the clause.",
        ),
        Weasel::OpenEnded => (
            format!(
                "{} `{w}`",
                lang.t("open-ended list cannot be checked completely:", "列挙が閉じていないため網羅を検査できません:")
            ),
            "open-ended",
            "List every member, or reference a type/table that does.",
        ),
        Weasel::Placeholder => (
            format!("{} `{w}`", lang.t("unresolved placeholder:", "未確定のプレースホルダが残っています:")),
            "placeholder",
            "Decide the value before the spec gates anything, or move it out of the normative text.",
        ),
        Weasel::Reference => (
            format!(
                "{} `{w}`",
                lang.t("reference depends on context outside the sentence:", "指示語の参照先が文の外にあり曖昧です:")
            ),
            "ambiguous reference",
            "Name the thing again, or link to the requirement id.",
        ),
        Weasel::Subjective => (
            format!("{} `{w}`", lang.t("subjective quality cannot be tested:", "主観的な品質はテストできません:")),
            "subjective",
            "Turn it into an observable criterion (task time, error rate, steps, WCAG level, ...).",
        ),
        Weasel::Speculative => (
            format!(
                "{} `{w}`",
                lang.t("speculative wording in a normative statement:", "規範文に推量表現があります:")
            ),
            "speculative",
            "A requirement states what must hold; move assumptions to a rationale or an assumption list.",
        ),
        Weasel::DoubleNegative => (
            format!(
                "{} `{w}`",
                lang.t("double negative obscures the obligation:", "二重否定で義務の向きが読み取りにくくなっています:")
            ),
            "double negative",
            "Rewrite it as a positive statement.",
        ),
    }
}

fn weasel_help(lang: Lang, k: Weasel) -> &'static str {
    match (lang, k) {
        (Lang::Ja, Weasel::Vague) => "数値・単位・上限など、合否を判定できる条件に置き換えてください（例: 「最大3回、1秒間隔で」）",
        (Lang::Ja, Weasel::Loophole) => "例外を明示するか、この句を削除してください",
        (Lang::Ja, Weasel::OpenEnded) => "要素をすべて列挙するか、それを定義する型・表を参照してください",
        (Lang::Ja, Weasel::Placeholder) => "ゲートに使う前に値を確定するか、規範文の外へ移してください",
        (Lang::Ja, Weasel::Reference) => "対象をもう一度名指しするか、要件IDで参照してください",
        (Lang::Ja, Weasel::Subjective) => "観測できる基準（作業時間、エラー率、手順数、WCAG レベル等）に置き換えてください",
        (Lang::Ja, Weasel::Speculative) => "要件には成り立つべきことを書き、前提は根拠や前提一覧へ移してください",
        (Lang::Ja, Weasel::DoubleNegative) => "肯定文に書き換えてください",
        (_, k) => weasel_message(Lang::En, k, "").2,
    }
}

/// Normative units: (requirement index or None, text, lines, strength).
fn normative_units<'s>(ctx: &'s Ctx<'s>) -> Vec<(Option<usize>, String, Vec<usize>, Option<Strength>)> {
    let mut out = Vec::new();
    for (i, r) in ctx.spec.requirements.iter().enumerate() {
        let mut t = r.title.clone().unwrap_or_default();
        if !r.text.is_empty() {
            if !t.is_empty() {
                t.push('\n');
            }
            t.push_str(&r.text);
        }
        let mut lines = ctx.req_lines.get(&i).cloned().unwrap_or_default();
        for l in r.line..=r.end_line {
            if !lines.contains(&l) {
                lines.push(l);
            }
        }
        out.push((Some(i), t, lines, r.strength));
    }
    for s in &ctx.spec.statements {
        out.push((None, s.text.clone(), vec![s.line, s.line + 1, s.line + 2], Some(s.strength)));
    }
    out
}

/// Comparable core of a normative sentence: modal and polarity removed.
fn core(sentence: &str) -> Option<String> {
    let p = prose(sentence);
    let mut s = p.clone();
    let modals = lexicon::find_modals(&p);
    let m = modals.first()?;
    s.replace_range(m.start..m.end, " ");
    let mut s = text::trim_punct(&s).to_string();
    if m.english {
        let l = s.to_lowercase();
        let words: Vec<&str> = l.split_whitespace().filter(|w| !matches!(*w, "not" | "never" | "be" | "do")).collect();
        s = words.join(" ");
    } else {
        s = text::strip_trailing_hiragana(s.trim()).to_string();
        s = s.trim_end_matches(['を', 'に', 'は', 'が']).to_string();
    }
    let s: String = text::nfkc(&s)
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '、' | ',' | '。' | '.'))
        .collect();
    (s.chars().count() >= 4).then_some(s)
}

pub fn run(ctx: &Ctx) -> Vec<Diagnostic> {
    let mut d: Vec<Diagnostic> = Vec::new();
    let lang = ctx.lang;
    let spec = ctx.spec;
    let src = ctx.src;
    let mut finder = Finder { src, cursor: HashMap::new() };

    // ---- Document structure -------------------------------------------
    let mut prev_level: Option<u8> = None;
    for s in &spec.sections {
        if let Some(p) = prev_level {
            if s.level > p + 1 {
                d.push(
                    Diagnostic::warning(
                        "RB0101",
                        s.line,
                        format!("{} h{p} → h{}", lang.t("heading level skipped:", "見出しレベルが飛んでいます:"), s.level),
                    )
                    .help(lang.t(
                        "nest headings one level at a time so the section tree is unambiguous",
                        "セクション構造が一意になるよう、見出しは1段ずつ下げてください",
                    )),
                );
            }
        }
        prev_level = Some(s.level);
    }
    let mut seen_titles: HashMap<(Option<usize>, String), usize> = HashMap::new();
    for s in &spec.sections {
        let key = (s.parent, text::nfkc(&s.title).to_lowercase());
        if let Some(&first) = seen_titles.get(&key) {
            d.push(
                Diagnostic::warning(
                    "RB0102",
                    s.line,
                    format!(
                        "{} `{}`",
                        lang.t("duplicate heading in the same section:", "同じ階層に同名の見出しがあります:"),
                        s.title
                    ),
                )
                .related(first, lang.t("first heading", "最初の見出し")),
            );
        } else {
            seen_titles.insert(key, s.line);
        }
    }
    let anchors: Vec<&str> = spec.sections.iter().map(|s| s.anchor.as_str()).collect();
    for r in spec.references.iter().filter(|r| r.kind == "anchor" && !r.resolved) {
        let mut diag = Diagnostic::error(
            "RB0103",
            r.line,
            format!("{} `#{}`", lang.t("link points to no heading:", "リンク先の見出しがありません:"), r.target),
        )
        .req(r.from.as_deref());
        if let Some((c, e)) = src.find_on_line(r.line, &format!("#{}", r.target), 1) {
            diag = diag.cols(c, e);
        }
        if let Some(s) = suggest(&r.target, &anchors) {
            diag = diag.help(format!("{} `#{s}`?", lang.t("did you mean", "もしかして")));
        }
        d.push(diag);
    }

    // ---- Requirements ---------------------------------------------------
    let mut first_by_id: HashMap<&str, usize> = HashMap::new();
    for r in &spec.requirements {
        if let Some(&l) = first_by_id.get(r.id.as_str()) {
            d.push(
                Diagnostic::error(
                    "RB0201",
                    r.line,
                    format!("{} `{}`", lang.t("duplicate requirement id", "要件IDが重複しています"), r.id),
                )
                .req(Some(&r.id))
                .related(l, lang.t("first defined here", "最初の定義"))
                .cols_of(src, r.line, &r.id),
            );
        } else {
            first_by_id.insert(&r.id, r.line);
        }
    }
    let ids: Vec<&str> = spec.requirements.iter().map(|r| r.id.as_str()).collect();
    for r in spec.references.iter().filter(|r| r.kind == "requirement" && !r.resolved) {
        let mut diag = Diagnostic::error(
            "RB0202",
            r.line,
            format!(
                "{} `{}`",
                lang.t("reference to an undefined requirement", "未定義の要件を参照しています"),
                r.target
            ),
        )
        .req(r.from.as_deref())
        .cols_of(src, r.line, &r.target);
        if let Some(s) = suggest(&r.target, &ids) {
            diag = diag.help(format!("{} `{s}`?", lang.t("did you mean", "もしかして")));
        }
        d.push(diag);
    }
    for r in &spec.requirements {
        let empty = r.text.trim().is_empty() && r.title.as_deref().unwrap_or("").trim().is_empty();
        if empty {
            d.push(
                Diagnostic::error(
                    "RB0213",
                    r.line,
                    format!(
                        "{} `{}`",
                        lang.t("requirement has an id but no statement:", "要件にIDだけがあり本文がありません:"),
                        r.id
                    ),
                )
                .req(Some(&r.id)),
            );
            continue;
        }
        // In a task list or changelog (ids, but no obligation keyword anywhere),
        // the ids are not requirement ids.
        if r.strength.is_none() && spec.requirements.iter().any(|x| x.strength.is_some()) {
            d.push(
                Diagnostic::warning(
                    "RB0203",
                    r.line,
                    format!(
                        "{} `{}`",
                        lang.t(
                            "requirement states no obligation (no MUST/SHOULD/MAY keyword):",
                            "要件に義務の強さを示す語がありません（しなければならない/すべきである/してもよい 等）:"
                        ),
                        r.id
                    ),
                )
                .req(Some(&r.id))
                .help(lang.t(
                    "use RFC 2119 keywords (MUST, MUST NOT, SHOULD, MAY) so readers and tools agree on the strength",
                    "「〜しなければならない」「〜してはならない」「〜することが望ましい」「〜してもよい」等で強さを明示してください",
                )),
            );
        }
    }
    // A document that uses no ids at all is not (yet) an id-based spec: one
    // summary instead of a warning per sentence.
    if spec.requirements.is_empty() && !spec.statements.is_empty() {
        let first = &spec.statements[0];
        let mut diag = Diagnostic::note(
            "RB0204",
            first.line,
            format!(
                "{} {}",
                spec.statements.len(),
                lang.t(
                    if spec.statements.len() == 1 {
                        "normative statement, without a requirement id"
                    } else {
                        "normative statements, none with a requirement id"
                    },
                    "件の規範文があり、要件IDが1つもありません"
                )
            ),
        )
        .help(lang.t(
            "give each obligation an id (`- **AREA-001** ...`) so it can be traced, referenced and gated",
            "義務ごとに ID を付けてください（`- **AREA-001** ...`）。追跡・参照・ゲート化できるようになります",
        ));
        diag.notes.push(
            spec.statements.iter().take(8).map(|s| format!("L{}", s.line)).collect::<Vec<_>>().join(", ")
                + if spec.statements.len() > 8 { ", …" } else { "" },
        );
        d.push(diag);
    }
    for s in spec.statements.iter().filter(|_| !spec.requirements.is_empty()) {
        let mut diag = Diagnostic::warning(
            "RB0204",
            s.line,
            format!(
                "{} \"{}\"",
                lang.t("normative statement has no requirement id:", "規範文に要件IDがありません:"),
                truncate(&s.text, 48)
            ),
        )
        .help(lang.t(
            "give it an id (`- **AREA-001** ...`) so it can be traced, referenced and gated",
            "ID を付けてください（`- **AREA-001** ...`）。追跡・参照・ゲート化できるようになります",
        ));
        if let Some((l, c, e)) = finder.find(&[s.line, s.line + 1, s.line + 2], &s.keyword) {
            diag.line = l;
            diag = diag.cols(c, e).label(s.strength.keyword());
        }
        d.push(diag);
    }
    for (i, r) in spec.requirements.iter().enumerate() {
        let body = format!("{}\n{}", r.title.clone().unwrap_or_default(), r.text);
        let p = prose(&body);
        let normative: Vec<(String, Strength)> = text::sentences(&p)
            .into_iter()
            .filter_map(|(_, s)| lexicon::find_modals(s).first().map(|m| (text::squash(s), m.strength)))
            .collect();
        if normative.len() >= 2 {
            let lines = ctx.req_lines.get(&i).cloned().unwrap_or_else(|| vec![r.line]);
            let at = lines.get(1).copied().unwrap_or(r.line);
            let mut diag = Diagnostic::warning(
                "RB0205",
                at,
                format!(
                    "{} `{}` ({} {})",
                    lang.t("compound requirement:", "複合要件です:"),
                    r.id,
                    normative.len(),
                    lang.t("normative statements", "個の規範文")
                ),
            )
            .req(Some(&r.id))
            .help(lang.t(
                "split it into one requirement per obligation so each can pass or fail on its own",
                "義務ごとに要件を分けてください。個別に合否を判定できるようになります",
            ));
            if at != r.line {
                diag = diag.related(r.line, lang.t("requirement starts here", "要件の開始位置"));
            }
            for (k, s) in &normative {
                diag.notes.push(format!("{}: {}", s.keyword(), truncate(k, 60)));
            }
            d.push(diag);
        }
    }
    // RFC 8174: lowercase keywords are not normative once uppercase ones are used.
    let mut upper_used = false;
    let mut lower_hits: Vec<(usize, String)> = Vec::new();
    for (_, t, lines, _) in normative_units(ctx) {
        for (_, s) in text::sentences(&prose(&t)) {
            for m in lexicon::find_modals(s) {
                if m.english {
                    if m.rfc_upper {
                        upper_used = true;
                    } else {
                        lower_hits.push((lines[0], m.text.clone()));
                    }
                }
            }
        }
    }
    if upper_used {
        for (line, w) in lower_hits {
            let mut diag = Diagnostic::note(
                "RB0206",
                line,
                format!(
                    "{} `{w}`",
                    lang.t(
                        "lowercase keyword in a document that uses RFC 2119 uppercase keywords:",
                        "RFC 2119 の大文字キーワードを使う文書に小文字のキーワードがあります:"
                    )
                ),
            )
            .help(lang.t(
                "under RFC 8174 only UPPERCASE keywords are normative; write it in uppercase or rephrase",
                "RFC 8174 では大文字のみが規範的です。大文字にするか言い換えてください",
            ));
            if let Some((l, c, e)) = finder.find(&[line, line + 1], &w) {
                diag.line = l;
                diag = diag.cols(c, e);
            }
            d.push(diag);
        }
    }
    let mut widths: BTreeMap<String, Vec<(usize, &Requirement)>> = BTreeMap::new();
    for r in &spec.requirements {
        if let Some(p) = extract::id_prefix(&r.id) {
            let digits = r.id.len() - p.len() - 1;
            widths.entry(p).or_default().push((digits, r));
        }
    }
    for (p, v) in &widths {
        let mut count: BTreeMap<usize, usize> = BTreeMap::new();
        for (w, _) in v {
            *count.entry(*w).or_default() += 1;
        }
        if count.len() > 1 {
            let common = count.iter().max_by_key(|(w, c)| (**c, std::cmp::Reverse(**w))).map(|(w, _)| *w).unwrap_or(0);
            for (w, r) in v.iter().filter(|(w, _)| *w != common) {
                d.push(
                    Diagnostic::note(
                        "RB0207",
                        r.line,
                        format!(
                            "{} `{}` ({} {p}-{})",
                            lang.t("id format differs from its siblings:", "ID の書式が同じ接頭辞の他の ID と異なります:"),
                            r.id,
                            lang.t("usual:", "通常:"),
                            "0".repeat(common.max(1))
                        ),
                    )
                    .req(Some(&r.id))
                    .cols_of(src, r.line, &r.id),
                );
                let _ = w;
            }
        }
    }
    let mut texts: HashMap<String, &Requirement> = HashMap::new();
    for r in &spec.requirements {
        let k: String = text::nfkc(&r.text)
            .chars()
            .filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation() && !matches!(c, '。' | '、'))
            .collect();
        if k.chars().count() < 6 {
            continue;
        }
        if let Some(first) = texts.get(&k) {
            d.push(
                Diagnostic::warning(
                    "RB0208",
                    r.line,
                    format!(
                        "{} `{}` = `{}`",
                        lang.t("duplicate requirement text:", "要件の本文が重複しています:"),
                        r.id,
                        first.id
                    ),
                )
                .req(Some(&r.id))
                .related(first.line, lang.t("same text here", "同じ本文")),
            );
        } else {
            texts.insert(k, r);
        }
    }
    let ungated: Vec<&Requirement> = spec
        .requirements
        .iter()
        .filter(|r| r.strength.is_some_and(Strength::is_mandatory) && r.verification == Verification::None)
        .collect();
    if let Some(first) = ungated.first() {
        let ids: Vec<String> = ungated.iter().map(|r| format!("{} (L{})", r.id, r.line)).collect();
        let mut diag = Diagnostic::note(
            "RB0209",
            first.line,
            format!(
                "{} {}",
                ungated.len(),
                lang.t(
                    if ungated.len() == 1 {
                        "mandatory requirement is not backed by any deterministic check"
                    } else {
                        "mandatory requirements are not backed by any deterministic check"
                    },
                    "件の必須要件を裏付ける決定論的な検査がありません"
                )
            ),
        )
        .help(lang.t(
            "add `Verify: `<meta-lang check>``, a decision table, a state machine, or `Trace: `tests/**`` so the gate can fail",
            "`検証: `<meta-lang の検査>``、判定表、状態遷移、`テスト: `tests/**`` のいずれかを付けるとゲートで落とせるようになります",
        ));
        diag.notes.push(ids.join(", "));
        // A model below an unrelated sentence proves nothing about it.
        let unrelated: Vec<&str> = ungated
            .iter()
            .filter(|r| !(r.decisions.is_empty() && r.machines.is_empty()) && !spec.claims.iter().any(|c| c.requirement.as_ref() == Some(&r.id)))
            .map(|r| r.id.as_str())
            .collect();
        if !unrelated.is_empty() {
            diag.notes.push(format!(
                "{} {}",
                unrelated.join(", "),
                lang.t(
                    "has a table or state machine, but the text does not say that it defines the requirement; write `… MUST follow this table`",
                    "には表や状態遷移が付いていますが、本文がそれを参照していません。「次の表に従わなければならない」のように書いてください"
                )
            ));
        }
        d.push(diag);
    }
    // Contradictions: the same core with opposite polarity.
    let mut cores: Vec<(String, bool, Strength, usize, Option<&str>, String)> = Vec::new();
    for r in &spec.requirements {
        let body = if r.text.is_empty() {
            r.title.clone().unwrap_or_default()
        } else {
            r.text.clone()
        };
        for (_, s) in text::sentences(&body) {
            if let (Some(c), Some((st, _))) = (core(s), lexicon::strength_of(&prose(s))) {
                cores.push((c, st.is_negative(), st, r.line, Some(r.id.as_str()), truncate(s, 40)));
            }
        }
    }
    for s in &spec.statements {
        if let Some(c) = core(&s.text) {
            cores.push((c, s.strength.is_negative(), s.strength, s.line, None, truncate(&s.text, 40)));
        }
    }
    let mut reported: HashSet<(usize, usize)> = HashSet::new();
    for (i, a) in cores.iter().enumerate() {
        for b in cores.iter().skip(i + 1) {
            if a.0 == b.0 && a.1 != b.1 && (a.4 != b.4 || a.4.is_none()) && reported.insert((a.3, b.3)) {
                let both_mandatory = a.2.is_mandatory() && b.2.is_mandatory();
                let pos_may = matches!(a.2, Strength::May) || matches!(b.2, Strength::May);
                let sev = if both_mandatory || pos_may { Severity::Error } else { Severity::Warning };
                d.push(
                    Diagnostic::new(
                        "RB0210",
                        sev,
                        b.3,
                        format!(
                            "{} {} `{}` ↔ {} `{}`",
                            lang.t("contradictory requirements:", "要件が矛盾しています:"),
                            b.4.unwrap_or(""),
                            b.2.keyword(),
                            a.4.unwrap_or(""),
                            a.2.keyword()
                        ),
                    )
                    .req(b.4)
                    .related(a.3, format!("\"{}\"", a.5))
                    .note_line(format!("\"{}\"", b.5)),
                );
            }
        }
    }

    // ---- Language -------------------------------------------------------
    let mut seen_hits: HashSet<(usize, usize)> = HashSet::new();
    for (ri, t, lines, _) in normative_units(ctx) {
        let rid = ri.map(|i| spec.requirements[i].id.as_str());
        let p = prose(&t);
        for h in lexicon::find_weasels(&p) {
            let (msg, label, _) = weasel_message(lang, h.kind, &h.text);
            let mut diag = Diagnostic::new(
                h.kind.code(),
                if h.kind == Weasel::Placeholder { Severity::Error } else { Severity::Warning },
                lines[0],
                msg,
            )
            .req(rid)
            .label(label)
            .help(weasel_help(lang, h.kind));
            if let Some((l, c, e)) = finder.find(&lines, &h.text) {
                if !seen_hits.insert((l, c)) {
                    continue;
                }
                diag.line = l;
                diag = diag.cols(c, e);
            }
            d.push(diag);
        }
    }
    for sc in &spec.scenarios {
        for (i, step) in sc.then.iter().enumerate() {
            for h in lexicon::find_weasels(&prose(step)) {
                let lines: Vec<usize> = (sc.line..sc.line + 12 + i).collect();
                if let Some((l, c, e)) = finder.find(&lines, &h.text) {
                    if !seen_hits.insert((l, c)) {
                        continue;
                    }
                    let (msg, label, _) = weasel_message(lang, h.kind, &h.text);
                    d.push(
                        Diagnostic::warning(h.kind.code(), l, msg)
                            .cols(c, e)
                            .label(label)
                            .req(sc.requirement.as_deref())
                            .help(weasel_help(lang, h.kind)),
                    );
                }
            }
        }
    }
    // Placeholders anywhere in prose (headings, tables, paragraphs).
    for (line, t) in prose_lines(ctx.doc) {
        for h in lexicon::find_weasels(&prose(&t)) {
            if h.kind != Weasel::Placeholder {
                continue;
            }
            if let Some((l, c, e)) = finder.find(&[line], &h.text) {
                if !seen_hits.insert((l, c)) {
                    continue;
                }
                let (msg, label, _) = weasel_message(lang, h.kind, &h.text);
                d.push(
                    Diagnostic::warning(h.kind.code(), l, msg)
                        .cols(c, e)
                        .label(label)
                        .help(weasel_help(lang, h.kind)),
                );
            }
        }
    }

    // ---- Terms ----------------------------------------------------------
    let mut term_seen: HashMap<String, &Term> = HashMap::new();
    for t in &spec.glossary {
        let k = text::nfkc(&t.term).to_lowercase();
        if let Some(first) = term_seen.get(&k) {
            let sev = if text::squash(&first.definition) == text::squash(&t.definition) {
                Severity::Warning
            } else {
                Severity::Error
            };
            d.push(
                Diagnostic::new(
                    "RB0401",
                    sev,
                    t.line,
                    format!("{} `{}`", lang.t("term defined twice:", "用語が二重に定義されています:"), t.term),
                )
                .related(first.line, lang.t("first definition", "最初の定義")),
            );
        } else {
            term_seen.insert(k, t);
        }
    }
    let def_lines: HashSet<usize> = spec.glossary.iter().map(|t| t.line).collect();
    let body_text: String = prose_lines(ctx.doc)
        .into_iter()
        .filter(|(l, _)| !def_lines.contains(l))
        .map(|(_, t)| t)
        .collect::<Vec<_>>()
        .join("\n");
    let body_norm = text::nfkc(&body_text).to_lowercase();
    for t in &spec.glossary {
        let used = std::iter::once(&t.term)
            .chain(t.aliases.iter())
            .any(|w| body_norm.contains(&text::nfkc(w).to_lowercase()));
        if !used {
            d.push(
                Diagnostic::note(
                    "RB0402",
                    t.line,
                    format!(
                        "{} `{}`",
                        lang.t("defined term is never used:", "定義した用語が本文で使われていません:"),
                        t.term
                    ),
                )
                .cols_of(src, t.line, &t.term),
            );
        }
    }
    notation_variants(ctx, &mut d);
    if !spec.glossary.is_empty() {
        let known: HashSet<String> = spec
            .glossary
            .iter()
            .flat_map(|t| std::iter::once(t.term.clone()).chain(t.aliases.clone()))
            .map(|s| text::nfkc(&s).to_lowercase())
            .collect();
        // A term, not a quotation: short, no sentence punctuation.
        let re = regex::Regex::new(r"「([^」\s、。，．,.!?！？]{1,12})」").unwrap();
        for (_, t, lines, _) in normative_units(ctx) {
            for c in re.captures_iter(&t) {
                let w = c.get(1).unwrap().as_str();
                if !known.contains(&text::nfkc(w).to_lowercase()) {
                    let mut diag = Diagnostic::note(
                        "RB0404",
                        lines[0],
                        format!(
                            "{} 「{w}」",
                            lang.t("quoted term is not in the glossary:", "かぎ括弧の用語が用語集にありません:")
                        ),
                    );
                    if let Some((l, cc, e)) = finder.find(&lines, w) {
                        diag.line = l;
                        diag = diag.cols(cc, e);
                    }
                    d.push(diag);
                }
            }
        }
    }

    // ---- Constraints ----------------------------------------------------
    let cs = &spec.constraints;
    for (i, a) in cs.iter().enumerate() {
        for b in cs.iter().skip(i + 1) {
            if a.key == b.key && constraint::conflicts(a, b) {
                d.push(
                    Diagnostic::error(
                        "RB0701",
                        b.line,
                        format!(
                            "{} `{}`: {} ↔ {}",
                            lang.t("contradictory numeric constraints on", "数値制約が矛盾しています:"),
                            b.subject,
                            constraint::describe(b),
                            constraint::describe(a)
                        ),
                    )
                    .req(b.requirement.as_deref())
                    .related(a.line, format!("\"{}\"", a.text))
                    .note_line(lang.t("no value satisfies both", "両方を満たす値が存在しません"))
                    .cols_of(src, b.line, &b.text),
                );
            }
        }
    }
    let mut fam_by_subject: HashMap<String, (String, usize, String)> = HashMap::new();
    for c in cs {
        let s = text::nfkc(&c.subject).to_lowercase();
        let fam = c.unit.as_deref().map(|u| constraint::unit_family(u).0).unwrap_or_default();
        if fam.is_empty() {
            continue;
        }
        match fam_by_subject.get(&s) {
            Some((f, line, u)) if *f != fam => d.push(
                Diagnostic::warning(
                    "RB0702",
                    c.line,
                    format!(
                        "{} `{}`: `{}` / `{}`",
                        lang.t("constraints on the same subject use incompatible units:", "同じ対象の制約で単位系が異なります:"),
                        c.subject,
                        u,
                        c.unit.clone().unwrap_or_default()
                    ),
                )
                .req(c.requirement.as_deref())
                .related(*line, lang.t("other unit here", "もう一方の単位")),
            ),
            Some(_) => {}
            None => {
                fam_by_subject.insert(s, (fam, c.line, c.unit.clone().unwrap_or_default()));
            }
        }
    }

    // ---- Scenarios ------------------------------------------------------
    for s in &spec.scenarios {
        let name = s.name.clone().unwrap_or_else(|| lang.t("scenario", "シナリオ").to_string());
        if s.then.is_empty() {
            d.push(
                Diagnostic::error(
                    "RB0801",
                    s.line,
                    format!(
                        "{} `{name}`",
                        lang.t("scenario has no expected outcome (Then):", "シナリオに期待結果（Then / ならば）がありません:")
                    ),
                )
                .req(s.requirement.as_deref()),
            );
        }
        if s.when.is_empty() && !s.then.is_empty() {
            d.push(
                Diagnostic::warning(
                    "RB0802",
                    s.line,
                    format!(
                        "{} `{name}`",
                        lang.t("scenario has no action (When):", "シナリオに操作（When / もし）がありません:")
                    ),
                )
                .req(s.requirement.as_deref()),
            );
        }
    }
    d.extend(crate::contract::validate_scenarios(spec, lang));
    d
}

trait ColsOf {
    fn cols_of(self, src: &SourceFile, line: usize, needle: &str) -> Self;
}

impl ColsOf for Diagnostic {
    fn cols_of(self, src: &SourceFile, line: usize, needle: &str) -> Self {
        match src.find_on_line(line, needle, 1) {
            Some((c, e)) => self.cols(c, e),
            None => self,
        }
    }
}

fn truncate(s: &str, n: usize) -> String {
    let s = text::squash(s);
    if s.chars().count() <= n {
        s
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

/// (line, text) for every prose line: headings, paragraphs, list items and
/// table cells; code blocks excluded.
pub fn prose_lines(doc: &Document) -> Vec<(usize, String)> {
    fn walk(blocks: &[Block], out: &mut Vec<(usize, String)>) {
        for b in blocks {
            match b {
                Block::Heading { text, .. } | Block::Paragraph(text) => {
                    for (i, l) in text.display().lines().enumerate() {
                        out.push((text.line + i, l.to_string()));
                    }
                }
                Block::List { items, .. } => {
                    for it in items {
                        for (i, l) in it.text.display().lines().enumerate() {
                            out.push((it.line + i, l.to_string()));
                        }
                        walk(&it.children, out);
                    }
                }
                Block::Table(t) => {
                    for row in std::iter::once(&t.header).chain(t.rows.iter()) {
                        let joined: Vec<String> = row.cells.iter().map(|c| c.display()).collect();
                        out.push((row.line, joined.join(" | ")));
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&doc.blocks, &mut out);
    out
}

/// 表記ゆれ: katakana words that differ only by a trailing long-vowel mark
/// (`ユーザー` / `ユーザ`), and glossary terms written with different case.
fn notation_variants(ctx: &Ctx, d: &mut Vec<Diagnostic>) {
    let lang = ctx.lang;
    let re = regex::Regex::new(r"[ァ-ヶー]{2,}").unwrap();
    // key → surface → (count, first line)
    let mut forms: BTreeMap<String, BTreeMap<String, (usize, usize)>> = BTreeMap::new();
    for (line, t) in prose_lines(ctx.doc) {
        let t = text::nfkc(&prose(&t));
        for m in re.find_iter(&t) {
            let w = m.as_str();
            let key = w.trim_end_matches('ー').to_string();
            if key.chars().count() < 2 {
                continue;
            }
            let e = forms.entry(key).or_default().entry(w.to_string()).or_insert((0, line));
            e.0 += 1;
        }
    }
    for (_, surf) in forms {
        if surf.len() < 2 {
            continue;
        }
        let mut v: Vec<(String, usize, usize)> = surf.into_iter().map(|(w, (c, l))| (w, c, l)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
        let (main, _, main_line) = v[0].clone();
        for (w, n, line) in v.iter().skip(1) {
            let mut diag = Diagnostic::warning("RB0403", *line, format!("{} `{w}` / `{main}`", lang.t("inconsistent notation:", "表記ゆれ:")))
                .related(main_line, format!("`{main}`"))
                .note_line(format!("`{w}` ×{n}"))
                .help(lang.t(
                    "pick one spelling and use it everywhere (define it in the glossary)",
                    "表記を1つに統一してください（用語集で定義すると確実です）",
                ));
            if let Some((c, e)) = ctx.src.find_on_line(*line, w, 1) {
                diag = diag.cols(c, e);
            }
            d.push(diag);
        }
    }
    for t in &ctx.spec.glossary {
        if !t.term.chars().any(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        let lower = t.term.to_lowercase();
        for (line, s) in prose_lines(ctx.doc) {
            if line == t.line {
                continue;
            }
            let p = prose(&s);
            let pl = p.to_lowercase();
            let mut from = 0;
            while let Some(pos) = pl[from..].find(&lower) {
                let at = from + pos;
                let surface = &p[at..at + t.term.len()];
                let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_ascii_alphanumeric());
                // Only case differences after the first letter count (`Github` vs
                // `GitHub`); sentence-initial capitals and ALL-CAPS ids do not.
                let tail_differs = surface.get(1..) != t.term.get(1..);
                let all_caps = surface.chars().all(|c| !c.is_ascii_lowercase());
                let in_ident = matches!(p[at + t.term.len()..].chars().next(), Some('-' | '_')) || matches!(p[..at].chars().next_back(), Some('-' | '_'));
                if surface != t.term
                    && tail_differs
                    && !all_caps
                    && !in_ident
                    && boundary(p[..at].chars().next_back())
                    && boundary(p[at + t.term.len()..].chars().next())
                {
                    let mut diag = Diagnostic::warning(
                        "RB0403",
                        line,
                        format!("{} `{surface}` / `{}`", lang.t("inconsistent notation:", "表記ゆれ:"), t.term),
                    )
                    .related(t.line, lang.t("glossary spelling", "用語集の表記"));
                    if let Some((c, e)) = ctx.src.find_on_line(line, surface, 1) {
                        diag = diag.cols(c, e);
                    }
                    d.push(diag);
                }
                from = at + lower.len().max(1);
            }
        }
    }
}

/// `rubicon-disable` directives from HTML comments and front matter.
pub struct Suppressions {
    global: HashSet<String>,
    /// (from_line, to_line_inclusive, codes; empty = all)
    ranges: Vec<(usize, usize, HashSet<String>)>,
}

impl Suppressions {
    pub fn new(src: &SourceFile, doc: &Document, global: &[String]) -> Self {
        let mut ranges = Vec::new();
        let mut open: Vec<(usize, HashSet<String>)> = Vec::new();
        let next_content_line = |l: usize| -> usize {
            let mut n = l + 1;
            while n <= src.line_count() && src.line_text(n).trim().is_empty() {
                n += 1;
            }
            n
        };
        for (line, c) in &doc.comments {
            let body = c.trim().trim_start_matches("<!--").trim_end_matches("-->").trim();
            let mut parts = body.split_whitespace();
            let Some(cmd) = parts.next() else { continue };
            let codes: HashSet<String> = parts.map(|s| s.trim_matches(',').to_uppercase()).filter(|s| !s.is_empty()).collect();
            match cmd {
                "rubicon-disable" => open.push((*line, codes)),
                "rubicon-enable" => {
                    if let Some((from, cs)) = open.pop() {
                        ranges.push((from, *line, cs));
                    }
                }
                "rubicon-disable-line" => ranges.push((*line, *line, codes)),
                "rubicon-disable-next-line" => {
                    let n = next_content_line(*line);
                    ranges.push((n, n, codes));
                }
                _ => {}
            }
        }
        for (from, cs) in open {
            ranges.push((from, usize::MAX, cs));
        }
        Suppressions {
            global: global.iter().map(|s| s.to_uppercase()).collect(),
            ranges,
        }
    }

    pub fn allows(&self, d: &Diagnostic) -> bool {
        if self.global.contains(d.code) {
            return false;
        }
        !self
            .ranges
            .iter()
            .any(|(a, b, cs)| d.line >= *a && d.line <= *b && (cs.is_empty() || cs.contains(d.code)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cores_match_across_polarity() {
        assert_eq!(core("ログを出力しなければならない。"), core("ログを出力してはならない。"));
        assert_eq!(core("ログを出力すること。"), core("ログを出力しないこと。"));
        assert_eq!(core("The API MUST log errors."), core("The API MUST NOT log errors."));
        assert_ne!(core("ログを出力しなければならない。"), core("ログを保存してはならない。"));
    }

    #[test]
    fn suggestions() {
        assert_eq!(suggest("PAY-01", &["PAY-001", "AUTH-001"]), Some("PAY-001"));
        assert_eq!(suggest("XYZ", &["PAY-001"]), None);
    }
}
