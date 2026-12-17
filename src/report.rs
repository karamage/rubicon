//! Reporters: human (rustc-style), agent, JSON, GitHub annotations, SARIF.

use serde_json::{json, Value};

use crate::analyze::Analysis;
use crate::diag::{Diagnostic, Lang, Severity};
use crate::ir::*;
use crate::rules;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Human,
    Agent,
    Json,
    Jsonl,
    Github,
    Sarif,
}

impl Format {
    pub fn parse(s: &str) -> Option<Format> {
        Some(match s {
            "human" | "text" => Format::Human,
            "agent" | "llm" => Format::Agent,
            "json" => Format::Json,
            "jsonl" | "json-lines" | "ndjson" => Format::Jsonl,
            "github" | "gha" => Format::Github,
            "sarif" => Format::Sarif,
            _ => return None,
        })
    }
}

pub struct Style {
    pub color: bool,
}

impl Style {
    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }
    fn bold(&self, s: &str) -> String {
        self.paint("1", s)
    }
    fn dim(&self, s: &str) -> String {
        self.paint("2", s)
    }
    fn blue(&self, s: &str) -> String {
        self.paint("1;34", s)
    }
    fn green(&self, s: &str) -> String {
        self.paint("1;32", s)
    }
    fn sev(&self, sev: Severity, s: &str) -> String {
        match sev {
            Severity::Error => self.paint("1;31", s),
            Severity::Warning => self.paint("1;33", s),
            Severity::Note => self.paint("1;36", s),
        }
    }
}

fn gutter_width(lines: &[usize]) -> usize {
    lines.iter().map(|l| l.to_string().len()).max().unwrap_or(1)
}

pub fn render_diag(a: &Analysis, d: &Diagnostic, st: &Style) -> String {
    let src = &a.src;
    let mut out = String::new();
    let head = format!("{}[{}]", d.severity.label(), d.code);
    out.push_str(&format!("{}{} {}\n", st.sev(d.severity, &head), st.bold(":"), st.bold(&d.message)));
    let mut lines: Vec<usize> = vec![d.line];
    lines.extend(d.related.iter().map(|r| r.line));
    let w = gutter_width(&lines);
    let pad = " ".repeat(w);
    let loc = if d.col > 0 {
        format!("{}:{}:{}", d.file, d.line, d.col)
    } else {
        format!("{}:{}", d.file, d.line)
    };
    out.push_str(&format!("{}{} {}\n", pad, st.blue("-->"), loc));
    let text = src.line_text(d.line);
    if !text.is_empty() {
        out.push_str(&format!("{} {}\n", pad, st.blue("|")));
        out.push_str(&format!("{} {} {}\n", st.blue(&format!("{:>w$}", d.line)), st.blue("|"), text));
        if d.col > 0 {
            let before = src.display_width_before(d.line, d.col);
            let width = if d.end_col > d.col {
                src.display_width_between(d.line, d.col, d.end_col)
            } else {
                1
            };
            let carets = "^".repeat(width);
            let label = d.label.as_deref().map(|l| format!(" {l}")).unwrap_or_default();
            out.push_str(&format!(
                "{} {} {}{}\n",
                pad,
                st.blue("|"),
                " ".repeat(before),
                st.sev(d.severity, &format!("{carets}{label}"))
            ));
        }
    }
    for r in &d.related {
        let t = src.line_text(r.line);
        out.push_str(&format!("{} {}\n", pad, st.blue("|")));
        out.push_str(&format!("{} {} {}\n", st.blue(&format!("{:>w$}", r.line)), st.blue("|"), t));
        out.push_str(&format!("{} {} {}\n", pad, st.blue("|"), st.blue(&format!("- {}", r.message))));
    }
    for n in &d.notes {
        let n = n.replace('\n', &format!("\n{pad}         "));
        out.push_str(&format!("{} {} {}\n", pad, st.blue("="), format_args!("{} {}", st.bold("note:"), n)));
    }
    if let Some(h) = &d.help {
        out.push_str(&format!("{} {} {}\n", pad, st.blue("="), format_args!("{} {}", st.bold("help:"), h)));
    }
    out
}

fn bar(pct: u32, width: usize) -> String {
    let filled = (pct as usize * width + 50) / 100;
    format!("{}{}", "█".repeat(filled.min(width)), "░".repeat(width - filled.min(width)))
}

pub fn summary_lines(a: &Analysis, st: &Style, min_coverage: Option<u32>) -> String {
    let l = a.lang;
    let m = &a.spec.metrics;
    let mut out = String::new();
    let order = ["MUST", "MUST NOT", "SHOULD", "SHOULD NOT", "MAY", "NONE"];
    let strengths: Vec<String> = order.iter().filter_map(|k| m.by_strength.get(*k).map(|n| format!("{k} {n}"))).collect();
    let mut facts = vec![format!(
        "{} {}{}",
        m.requirements,
        l.t(if m.requirements == 1 { "requirement" } else { "requirements" }, "要件"),
        if strengths.is_empty() {
            String::new()
        } else {
            format!(" ({})", strengths.join(" · "))
        }
    )];
    let plural = |n: usize, one: &'static str, many: &'static str, ja: &'static str| -> String { format!("{n} {}", l.t(if n == 1 { one } else { many }, ja)) };
    if m.decisions > 0 {
        facts.push(plural(m.decisions, "decision table", "decision tables", "判定表"));
    }
    if m.machines > 0 {
        facts.push(plural(m.machines, "state machine", "state machines", "状態遷移"));
    }
    if m.constraints > 0 {
        facts.push(plural(m.constraints, "numeric constraint", "numeric constraints", "数値制約"));
    }
    if m.scenarios > 0 {
        facts.push(plural(m.scenarios, "scenario", "scenarios", "シナリオ"));
    }
    if m.terms > 0 {
        facts.push(plural(m.terms, "term", "terms", "用語"));
    }
    out.push_str(&format!("{} {}\n", st.bold(&a.src.path), st.dim(&format!("· {}", facts.join(" · ")))));
    // Proofs.
    for d in &a.spec.decisions {
        out.push_str(&format!(
            "  {}\n",
            verdict_line(l, st, &format!("{} `{}`", l.t("decision", "判定表"), d.name), d.line, d.verdict.as_ref())
        ));
    }
    for mm in &a.spec.machines {
        out.push_str(&format!(
            "  {}\n",
            verdict_line(l, st, &format!("{} `{}`", l.t("machine", "状態遷移"), mm.name), mm.line, mm.verdict.as_ref())
        ));
    }
    if m.normative > 0 {
        let gated = m.verification.proved + m.verification.checked + m.verification.traced;
        let min = min_coverage.map(|x| format!(" / min {x}%")).unwrap_or_default();
        out.push_str(&format!(
            "  {} {} {}%{}  {}\n",
            l.t("formalization", "形式化"),
            bar(m.coverage, 20),
            m.coverage,
            min,
            st.dim(&format!(
                "{gated}/{} {} · proved {} · checked {} · traced {} · none {}",
                m.normative,
                l.t("normative statements gated", "件の規範文をゲート化"),
                m.verification.proved,
                m.verification.checked,
                m.verification.traced,
                m.verification.none
            ))
        ));
    } else {
        out.push_str(&format!("  {}\n", st.dim(l.t("no normative statements found", "規範文が見つかりません"))));
    }
    out
}

/// Japanese for meta-lang's proof summaries (the IR keeps the original).
fn verdict_detail(l: Lang, v: Option<&Verdict>) -> String {
    let d = v.and_then(|v| v.detail.clone()).unwrap_or_default();
    if l != Lang::Ja {
        return d;
    }
    let mut out = d;
    for (re, to) in [
        (
            r"^complete and disjoint: (\d+) rows cover all (\d+) input partitions; (\d+) test vectors$",
            "網羅的かつ重複なし: $1 行で全 $2 区分を被覆、テストベクタ $3 件",
        ),
        (
            r"^complete \(first match wins\): (\d+) rows cover all (\d+) input partitions; (\d+) test vectors$",
            "網羅的（上の行が優先）: $1 行で全 $2 区分を被覆、テストベクタ $3 件",
        ),
        (
            r"^(\d+) rows checked on (\d+) sampled inputs \((\S+) policy\); (\d+) test vectors$",
            "$1 行を $2 件の標本入力で検査（$3）、テストベクタ $4 件",
        ),
        (r"(\d+) states?", "$1 状態"),
        (r"(\d+) transitions?", "$1 遷移"),
        (r"deadlock freedom proved over the full state space", "全状態空間でデッドロックがないことを証明"),
        (r"deadlock freedom checked \(bounded: ([^)]*)\)", "デッドロックがないことを有界検査（$1）"),
        (r"(\d+) reachability goals? witnessed", "到達目標 $1 件の到達例あり"),
    ] {
        out = regex::Regex::new(re).unwrap().replace_all(&out, to).into_owned();
    }
    out
}

fn verdict_line(l: Lang, st: &Style, what: &str, line: usize, v: Option<&Verdict>) -> String {
    match v.map(|v| &v.status) {
        Some(VerdictStatus::Proved) => format!("{} {what} {}", st.green("✓"), st.dim(&format!(":{line} {}", verdict_detail(l, v)))),
        Some(VerdictStatus::Bounded) => format!(
            "{} {what} {}",
            st.paint("1;33", "≈"),
            st.dim(&format!(
                ":{line} {} {}",
                verdict_detail(l, v),
                l.t(
                    "(declare finite domains to prove it exhaustively)",
                    "（定義域を有限に宣言すると網羅的に証明できます）"
                )
            ))
        ),
        Some(VerdictStatus::Failed) => format!(
            "{} {what} {}",
            st.paint("1;31", "✗"),
            st.dim(&format!(":{line} {}", l.t("counterexample found", "反例あり")))
        ),
        Some(VerdictStatus::Skipped) => format!(
            "{} {what} {}",
            st.dim("-"),
            st.dim(&format!(":{line} {}", l.t("not checked (fix the table first)", "未検査（先に表を修正）")))
        ),
        None => format!(
            "{} {what} {}",
            st.dim("?"),
            st.dim(&format!(":{line} {}", l.t("not proved (other errors)", "未証明（他のエラーあり）")))
        ),
    }
}

pub fn render_human(all: &[Analysis], st: &Style, min_coverage: Option<u32>, quiet: bool) -> String {
    let mut out = String::new();
    let (mut e, mut w, mut n) = (0, 0, 0);
    for a in all {
        for d in &a.diags {
            if quiet && d.severity == Severity::Note {
                continue;
            }
            out.push_str(&render_diag(a, d, st));
            out.push('\n');
        }
        e += a.errors();
        w += a.warnings();
        n += a.count(Severity::Note);
    }
    for a in all {
        out.push_str(&summary_lines(a, st, min_coverage.or(a.spec.meta.min_coverage)));
    }
    let l = all.first().map(|a| a.lang).unwrap_or(Lang::En);
    let status = if e > 0 {
        st.sev(Severity::Error, &format!("✗ {e} {}", l.t("errors", "エラー")))
    } else {
        st.green(&format!("✓ {}", l.t("no errors", "エラーなし")))
    };
    let sup: usize = all.iter().map(|a| a.suppressed).sum();
    out.push_str(&format!(
        "{status} {}\n",
        st.dim(&format!(
            "· {w} {} · {n} {}{}",
            l.t("warnings", "警告"),
            l.t("notes", "注記"),
            if sup > 0 {
                format!(" · {sup} {}", l.t("suppressed", "抑制"))
            } else {
                String::new()
            }
        ))
    ));
    out
}

pub fn render_agent(all: &[Analysis], min_coverage: Option<u32>) -> String {
    let mut out = String::new();
    for a in all {
        let l = a.lang;
        let m = &a.spec.metrics;
        let pass = a.errors() == 0;
        out.push_str(&format!(
            "rubicon: {} {} — {} errors, {} warnings; formalization {}%{}\n",
            if pass { "PASS" } else { "FAIL" },
            a.src.path,
            a.errors(),
            a.warnings(),
            m.coverage,
            min_coverage.or(a.spec.meta.min_coverage).map(|x| format!(" (min {x}%)")).unwrap_or_default()
        ));
        let mut ds: Vec<&Diagnostic> = a.diags.iter().filter(|d| d.severity != Severity::Note).collect();
        ds.sort_by_key(|d| (d.severity, d.line));
        if !ds.is_empty() {
            out.push_str(l.t(
                "Fix in this order (the Markdown is the source of truth; never edit the generated .meta):\n",
                "この順に修正してください（正本は Markdown です。生成された .meta は編集しないこと）:\n",
            ));
        }
        for (i, d) in ds.iter().enumerate() {
            out.push_str(&format!("{}. {}:{} {} {}\n", i + 1, d.file, d.line, d.code, d.message));
            let t = a.src.line_text(d.line).trim();
            if !t.is_empty() {
                out.push_str(&format!("   > {t}\n"));
            }
            for n in &d.notes {
                out.push_str(&format!("   note: {n}\n"));
            }
            for r in &d.related {
                out.push_str(&format!("   see {}:{}: {}\n", d.file, r.line, r.message));
            }
            if let Some(h) = &d.help {
                out.push_str(&format!("   fix: {h}\n"));
            }
        }
        let ungated: Vec<&Requirement> = a
            .spec
            .requirements
            .iter()
            .filter(|r| r.verification == Verification::None && r.strength.is_some_and(|s| s.is_mandatory()))
            .collect();
        if !ungated.is_empty() {
            out.push_str(l.t("Mandatory requirements with no deterministic check:\n", "決定論的な検査のない必須要件:\n"));
            for r in ungated {
                out.push_str(&format!("- {}:{} {}\n", a.src.path, r.line, r.id));
            }
        }
    }
    out
}

pub fn render_github(all: &[Analysis]) -> String {
    let mut out = String::new();
    for a in all {
        for d in &a.diags {
            let level = match d.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
                Severity::Note => "notice",
            };
            let col = if d.col > 0 { format!(",col={}", d.col) } else { String::new() };
            let mut msg = d.message.clone();
            for n in &d.notes {
                msg.push_str(&format!("%0Anote: {n}"));
            }
            if let Some(h) = &d.help {
                msg.push_str(&format!("%0Ahelp: {h}"));
            }
            out.push_str(&format!(
                "::{level} file={},line={}{col},title={}::{}\n",
                d.file,
                d.line,
                d.code,
                msg.replace('\n', "%0A")
            ));
        }
    }
    out
}

pub fn report_json(all: &[Analysis]) -> Value {
    let files: Vec<Value> = all
        .iter()
        .map(|a| {
            json!({
                "path": a.src.path,
                "spec": a.spec.meta.name,
                "lang": a.lang,
                "metrics": a.spec.metrics,
                "verdicts": {
                    "decisions": a.spec.decisions.iter().map(|d| json!({"name": d.name, "line": d.line, "verdict": d.verdict})).collect::<Vec<_>>(),
                    "machines": a.spec.machines.iter().map(|m| json!({"name": m.name, "line": m.line, "verdict": m.verdict})).collect::<Vec<_>>(),
                },
                "diagnostics": a.diags,
                "suppressed": a.suppressed,
            })
        })
        .collect();
    let errors: usize = all.iter().map(|a| a.errors()).sum();
    let warnings: usize = all.iter().map(|a| a.warnings()).sum();
    json!({
        "schema": "rubicon.report/v1",
        "tool": {"name": "rubicon", "version": env!("CARGO_PKG_VERSION")},
        "passed": errors == 0,
        "errors": errors,
        "warnings": warnings,
        "files": files,
    })
}

pub fn report_jsonl(all: &[Analysis]) -> String {
    let mut out = String::new();
    for a in all {
        out.push_str(
            &serde_json::to_string(&json!({
                "type": "spec_start",
                "path": a.src.path,
                "spec": a.spec.meta.name,
                "lang": a.lang,
                "coverage": a.spec.metrics.coverage,
            }))
            .unwrap(),
        );
        out.push('\n');
        for d in &a.diags {
            out.push_str(
                &serde_json::to_string(&json!({
                    "type": "diagnostic",
                    "code": d.code,
                    "severity": d.severity.label(),
                    "file": d.file,
                    "line": d.line,
                    "col": d.col,
                    "message": d.message,
                    "help": d.help,
                }))
                .unwrap(),
            );
            out.push('\n');
        }
        out.push_str(
            &serde_json::to_string(&json!({
                "type": "spec_done",
                "path": a.src.path,
                "spec": a.spec.meta.name,
                "passed": a.errors() == 0,
                "errors": a.errors(),
                "warnings": a.warnings(),
                "coverage": a.spec.metrics.coverage,
            }))
            .unwrap(),
        );
        out.push('\n');
    }
    out
}

pub fn report_sarif(all: &[Analysis]) -> Value {
    let lang = all.first().map(|a| a.lang).unwrap_or(Lang::En);
    let rules: Vec<Value> = rules::RULES
        .iter()
        .map(|r| {
            json!({
                "id": r.code,
                "name": r.title.0.replace(' ', ""),
                "shortDescription": {"text": r.title(lang)},
                "fullDescription": {"text": r.why(lang)},
                "helpUri": format!("https://github.com/karamage/rubicon/blob/main/docs/rules.md#{}", r.code.to_lowercase()),
                "defaultConfiguration": {"level": match r.severity { Severity::Error => "error", Severity::Warning => "warning", Severity::Note => "note" }},
            })
        })
        .collect();
    let mut results = Vec::new();
    for a in all {
        for d in &a.diags {
            let mut region = json!({"startLine": d.line});
            if d.col > 0 {
                region["startColumn"] = json!(d.col);
                if d.end_col > d.col {
                    region["endColumn"] = json!(d.end_col);
                }
            }
            let mut text = d.message.clone();
            if let Some(h) = &d.help {
                text.push_str(&format!(" — {h}"));
            }
            results.push(json!({
                "ruleId": d.code,
                "level": match d.severity { Severity::Error => "error", Severity::Warning => "warning", Severity::Note => "note" },
                "message": {"text": text},
                "locations": [{"physicalLocation": {"artifactLocation": {"uri": d.file}, "region": region}}],
            }));
        }
    }
    json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {"driver": {"name": "rubicon", "version": env!("CARGO_PKG_VERSION"), "informationUri": "https://github.com/karamage/rubicon", "rules": rules}},
            "results": results,
        }],
    })
}
