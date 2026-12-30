//! The pipeline: Markdown → blocks → IR → meta-lang proof → lint → metrics.

use std::path::{Path, PathBuf};

use crate::claims;
use crate::diag::{Diagnostic, Lang, Severity};
use crate::extract;
use crate::formal::{self, Generated};
use crate::frontmatter;
use crate::ir::*;
use crate::lint;
use crate::markdown::{self, Document};
use crate::source::SourceFile;

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Force the message language (default: front matter `lang`, else detected).
    pub lang: Option<Lang>,
    /// Skip the meta-lang proof (structure and language rules only).
    pub no_formal: bool,
    /// Minimum formalization coverage (overrides front matter `coverage`).
    pub min_coverage: Option<u32>,
}

pub struct Analysis {
    pub src: SourceFile,
    pub doc: Document,
    pub spec: Spec,
    pub diags: Vec<Diagnostic>,
    pub generated: Generated,
    pub suppressed: usize,
    pub lang: Lang,
    pub base_dir: PathBuf,
}

impl Analysis {
    pub fn count(&self, s: Severity) -> usize {
        self.diags.iter().filter(|d| d.severity == s).count()
    }

    pub fn errors(&self) -> usize {
        self.count(Severity::Error)
    }

    pub fn warnings(&self) -> usize {
        self.count(Severity::Warning)
    }
}

pub fn analyze_file(path: &Path, opts: &Options) -> Result<Analysis, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
    let display = path.to_string_lossy().replace('\\', "/");
    let base = path
        .canonicalize()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    Ok(analyze_source(SourceFile::new(display, text), &base, opts))
}

fn metrics(spec: &Spec) -> Metrics {
    let mut m = Metrics {
        requirements: spec.requirements.len(),
        unidentified: spec.statements.len(),
        normative: spec.requirements.len() + spec.statements.len(),
        decisions: spec.decisions.len(),
        machines: spec.machines.len(),
        constraints: spec.constraints.len(),
        scenarios: spec.scenarios.len(),
        terms: spec.glossary.len(),
        ..Default::default()
    };
    for r in &spec.requirements {
        let k = r.strength.map(|s| s.keyword().to_string()).unwrap_or_else(|| "NONE".to_string());
        *m.by_strength.entry(k).or_default() += 1;
        match r.verification {
            Verification::Proved => m.verification.proved += 1,
            Verification::Checked => m.verification.checked += 1,
            Verification::Traced => m.verification.traced += 1,
            Verification::None => m.verification.none += 1,
        }
    }
    m.verification.none += spec.statements.len();
    let gated = m.verification.proved + m.verification.checked + m.verification.traced;
    m.coverage = (gated * 100).checked_div(m.normative).unwrap_or(0) as u32;
    m
}

pub fn analyze_source(src: SourceFile, base_dir: &Path, opts: &Options) -> Analysis {
    if src.path.ends_with(".feature") {
        return analyze_feature(src, base_dir, opts);
    }
    let fm = frontmatter::parse(&src.text);
    let skip = fm.as_ref().map(|f| f.len).unwrap_or(0);
    let doc = markdown::parse(&src, skip);
    let lang = opts.lang.unwrap_or_else(|| extract::detect_lang(fm.as_ref(), &src));
    let ex = extract::extract(&src, fm.as_ref(), &doc, lang);
    let mut spec = ex.spec;
    let mut diags = ex.diags;
    spec.claims = claims::decide(&spec, &ex.sentences, lang);
    diags.extend(claims::diagnostics(&spec, lang));
    diags.extend(claims::undefined_events(&spec, lang));
    formal::assign_verification(&mut spec, &ex.sentences);
    let generated = if opts.no_formal {
        formal::generate(&spec)
    } else {
        let fr = formal::verify(&mut spec, base_dir, lang);
        diags.extend(fr.diags);
        fr.generated
    };
    spec.metrics = metrics(&spec);
    {
        let ctx = lint::Ctx {
            src: &src,
            doc: &doc,
            spec: &spec,
            lang,
            req_lines: &ex.req_lines,
        };
        diags.extend(lint::run(&ctx));
    }
    let min = opts.min_coverage.or(spec.meta.min_coverage);
    if let Some(min) = min {
        if spec.metrics.coverage < min {
            let line = frontmatter_line(&src, "coverage").unwrap_or(1);
            diags.push(
                Diagnostic::error("RB1001", line, format!(
                    "{} {}% < {}%",
                    lang.t("formalization coverage below the minimum:", "形式化カバレッジが下限を下回っています:"),
                    spec.metrics.coverage,
                    min
                ))
                .help(lang.t(
                    "give requirements a `Verify:` check, a decision table, a state machine or a `Trace:`; `rubicon check --format agent` lists the ungated ones",
                    "要件に `検証:`・判定表・状態遷移・`テスト:` を付けてください。`rubicon check --format agent` で未ゲートの要件を一覧できます",
                )),
            );
        }
    }
    let sup = lint::Suppressions::new(&src, &doc, &spec.meta.disable);
    let before = diags.len();
    diags.retain(|d| sup.allows(d));
    let suppressed = before - diags.len();
    for d in &mut diags {
        d.file = src.path.clone();
        if d.line == 0 {
            d.line = 1;
        }
    }
    diags.sort_by(|a, b| (a.line, a.col, a.severity, a.code).cmp(&(b.line, b.col, b.severity, b.code)));
    diags.dedup_by(|a, b| a.code == b.code && a.line == b.line && a.col == b.col && a.message == b.message);
    Analysis {
        src,
        doc,
        spec,
        diags,
        generated,
        suppressed,
        lang,
        base_dir: base_dir.to_path_buf(),
    }
}

fn analyze_feature(src: SourceFile, base_dir: &Path, opts: &Options) -> Analysis {
    let detected = if crate::text::looks_japanese(&src.text) { Lang::Ja } else { Lang::En };
    let lang = opts.lang.unwrap_or(detected);
    let parsed = crate::gherkin::parse_gherkin(&src.text, 1, lang, None);
    let lang = opts.lang.or_else(|| parsed.language.as_deref().and_then(Lang::parse)).unwrap_or(lang);
    let stem = Path::new(&src.path).file_stem().and_then(|s| s.to_str()).unwrap_or("feature");
    let name = crate::text::snake_case(stem).unwrap_or_else(|| "feature".to_string()).replace('_', "-");
    let doc = Document::default();
    let mut spec = Spec {
        schema: SCHEMA,
        source: SourceInfo {
            path: src.path.clone(),
            sha256: src.sha256(),
            lines: src.line_count(),
        },
        meta: SpecMeta {
            name,
            title: parsed.feature_name,
            tier: "standard".to_string(),
            lang,
            version: None,
            protect: Vec::new(),
            trace: Vec::new(),
            min_coverage: opts.min_coverage,
            gate: None,
            disable: Vec::new(),
            worker: None,
            review_command: None,
        },
        sections: Vec::new(),
        glossary: Vec::new(),
        types: Vec::new(),
        requirements: Vec::new(),
        statements: Vec::new(),
        decisions: Vec::new(),
        machines: Vec::new(),
        constraints: Vec::new(),
        claims: Vec::new(),
        backgrounds: parsed.backgrounds,
        scenarios: parsed.scenarios,
        references: Vec::new(),
        embedded: Vec::new(),
        metrics: Metrics::default(),
    };
    let mut diags = parsed.diags;
    spec.metrics = metrics(&spec);
    let req_lines = std::collections::HashMap::new();
    {
        let ctx = lint::Ctx {
            src: &src,
            doc: &doc,
            spec: &spec,
            lang,
            req_lines: &req_lines,
        };
        diags.extend(lint::run(&ctx));
    }
    let generated = formal::generate(&spec);
    for d in &mut diags {
        d.file = src.path.clone();
        if d.line == 0 {
            d.line = 1;
        }
    }
    diags.sort_by(|a, b| (a.line, a.col, a.severity, a.code).cmp(&(b.line, b.col, b.severity, b.code)));
    diags.dedup_by(|a, b| a.code == b.code && a.line == b.line && a.col == b.col && a.message == b.message);
    Analysis {
        src,
        doc,
        spec,
        diags,
        generated,
        suppressed: 0,
        lang,
        base_dir: base_dir.to_path_buf(),
    }
}

fn frontmatter_line(src: &SourceFile, key: &str) -> Option<usize> {
    frontmatter::parse(&src.text).and_then(|f| f.line(key))
}
