//! End-to-end tests of the `rubicon` binary.
//!
//! Golden files live in `tests/snapshots/`. After an intended output change,
//! regenerate them with `UPDATE_SNAPSHOTS=1 cargo test` and review the diff.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rubicon(args: &[&str]) -> Output {
    rubicon_in(&root(), args)
}

fn rubicon_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rubicon"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env_remove("LANG")
        .output()
        .expect("run rubicon")
}

fn stdout(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).expect("utf-8 stdout")
}

fn code(o: &Output) -> i32 {
    o.status.code().expect("exit code")
}

fn snapshot(name: &str, actual: &str) {
    let path = root().join("tests/snapshots").join(name);
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() || !path.exists() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap();
    if expected != actual {
        let diff: Vec<String> = expected
            .lines()
            .zip(actual.lines())
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .take(5)
            .map(|(i, (a, b))| format!("line {}:\n  - {a}\n  + {b}", i + 1))
            .collect();
        panic!(
            "snapshot {name} differs ({} vs {} lines)\n{}\nrun `UPDATE_SNAPSHOTS=1 cargo test` if the change is intended",
            expected.lines().count(),
            actual.lines().count(),
            diff.join("\n")
        );
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rubicon-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

// ---- check ------------------------------------------------------------

#[test]
fn clean_japanese_spec_passes_with_full_coverage() {
    let o = rubicon(&["check", "examples/checkout/spec.md"]);
    assert_eq!(code(&o), 0, "{}", stdout(&o));
    snapshot("checkout.human.txt", &stdout(&o));
}

#[test]
fn clean_english_spec_passes() {
    let o = rubicon(&["check", "examples/checkout-en/spec.md"]);
    assert_eq!(code(&o), 0, "{}", stdout(&o));
    snapshot("checkout-en.human.txt", &stdout(&o));
}

#[test]
fn broken_spec_reports_every_class_of_defect() {
    let o = rubicon(&["check", "examples/broken/spec.md"]);
    assert_eq!(code(&o), 1);
    snapshot("broken.human.txt", &stdout(&o));
}

#[test]
fn broken_spec_json_lists_expected_codes() {
    let o = rubicon(&["check", "examples/broken/spec.md", "--format", "json"]);
    assert_eq!(code(&o), 1);
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["schema"], "rubicon.report/v1");
    let codes: Vec<&str> = v["files"][0]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    for want in [
        "RB0103", "RB0201", "RB0202", "RB0203", "RB0205", "RB0301", "RB0302", "RB0303", "RB0304", "RB0403", "RB0501", "RB0502", "RB0210", "RB0601", "RB0602",
        "RB0603", "RB0701", "RB0801",
    ] {
        assert!(codes.contains(&want), "missing {want} in {codes:?}");
    }
    snapshot("broken.json", &stdout(&o));
}

#[test]
fn agent_format_is_compact_and_actionable() {
    let o = rubicon(&["check", "examples/broken/spec.md", "--format", "agent"]);
    assert_eq!(code(&o), 1);
    snapshot("broken.agent.txt", &stdout(&o));
}

#[test]
fn github_format_emits_annotations() {
    let o = rubicon(&["check", "examples/broken/spec.md", "--format", "github"]);
    let out = stdout(&o);
    assert!(out.contains("::error file=examples/broken/spec.md,line=27"), "{out}");
}

#[test]
fn sarif_is_valid_2_1_0() {
    let o = rubicon(&["check", "examples/broken/spec.md", "--format", "sarif"]);
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["version"], "2.1.0");
    let results = v["runs"][0]["results"].as_array().unwrap();
    assert!(!results.is_empty());
    for r in results {
        assert!(r["ruleId"].as_str().unwrap().starts_with("RB"));
        assert!(r["locations"][0]["physicalLocation"]["region"]["startLine"].as_u64().unwrap() >= 1);
    }
}

#[test]
fn strict_fails_on_warnings() {
    let d = temp_dir("strict");
    std::fs::write(d.join("spec.md"), "# S\n\n- **A-001** The API MUST respond quickly.\n  - Trace: `tests/**`\n").unwrap();
    assert_eq!(code(&rubicon_in(&d, &["check", "spec.md"])), 0);
    assert_eq!(code(&rubicon_in(&d, &["check", "spec.md", "--strict"])), 1);
}

#[test]
fn min_coverage_gate() {
    let d = temp_dir("coverage");
    std::fs::write(
        d.join("spec.md"),
        "# S\n\n- **A-001** Users MUST log in.\n- **A-002** Logs MUST NOT contain passwords.\n  - Verify: `files \"src/**\" must not contain /password=/`\n",
    )
    .unwrap();
    assert_eq!(code(&rubicon_in(&d, &["check", "spec.md", "--min-coverage", "50"])), 0);
    let o = rubicon_in(&d, &["check", "spec.md", "--min-coverage", "80"]);
    assert_eq!(code(&o), 1);
    assert!(stdout(&o).contains("RB1001"), "{}", stdout(&o));
}

#[test]
fn suppression_comments_silence_findings() {
    let d = temp_dir("suppress");
    std::fs::write(
        d.join("spec.md"),
        "# S\n\n<!-- rubicon-disable-next-line RB0301 -->\n- **A-001** The API MUST respond quickly.\n  - Trace: `tests/**`\n",
    )
    .unwrap();
    let o = rubicon_in(&d, &["check", "spec.md", "--strict"]);
    assert_eq!(code(&o), 0, "{}", stdout(&o));
}

#[test]
fn directories_are_walked_in_sorted_order() {
    let d = temp_dir("walk");
    std::fs::create_dir_all(d.join("specs/b")).unwrap();
    std::fs::create_dir_all(d.join("specs/node_modules")).unwrap();
    std::fs::write(d.join("specs/b/two.md"), "# Two\n").unwrap();
    std::fs::write(d.join("specs/one.md"), "# One\n").unwrap();
    std::fs::write(d.join("specs/node_modules/x.md"), "# X\n").unwrap();
    let o = rubicon_in(&d, &["check", "--format", "json"]);
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    let paths: Vec<&str> = v["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["specs/b/two.md", "specs/one.md"]);
}

#[test]
fn missing_file_is_a_usage_error() {
    let o = rubicon(&["check", "does/not/exist.md"]);
    assert_eq!(code(&o), 2);
}

// ---- scenes -----------------------------------------------------------

#[test]
fn ir_snapshot_and_schema_shape() {
    let o = rubicon(&["emit", "examples/checkout/spec.md", "--to", "ir"]);
    assert_eq!(code(&o), 0);
    let out = stdout(&o);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["schema"], "rubicon.spec/v1");
    assert_eq!(v["requirements"].as_array().unwrap().len(), 4);
    assert_eq!(v["decisions"][0]["verdict"]["status"], "proved");
    assert_eq!(v["machines"][0]["verdict"]["status"], "proved");
    snapshot("checkout.ir.json", &out);
}

#[test]
fn ir_is_deterministic() {
    let a = stdout(&rubicon(&["emit", "examples/checkout/spec.md", "--to", "ir"]));
    let b = stdout(&rubicon(&["emit", "examples/checkout/spec.md", "--to", "ir"]));
    assert_eq!(a, b);
    let m1 = stdout(&rubicon(&["emit", "examples/broken/spec.md", "--to", "meta"]));
    let m2 = stdout(&rubicon(&["emit", "examples/broken/spec.md", "--to", "meta"]));
    assert_eq!(m1, m2);
}

#[test]
fn crlf_and_lf_give_the_same_findings() {
    let d = temp_dir("crlf");
    let text = std::fs::read_to_string(root().join("examples/broken/spec.md")).unwrap();
    std::fs::write(d.join("spec.md"), text.replace('\n', "\r\n")).unwrap();
    let crlf = stdout(&rubicon_in(&d, &["check", "spec.md", "--format", "agent"]));
    std::fs::write(d.join("spec.md"), &text).unwrap();
    let lf = stdout(&rubicon_in(&d, &["check", "spec.md", "--format", "agent"]));
    assert_eq!(crlf, lf);
}

#[test]
fn meta_snapshot() {
    let o = rubicon(&["emit", "examples/checkout/spec.md", "--to", "meta"]);
    snapshot("checkout.meta", &stdout(&o));
}

#[test]
fn committed_example_gates_are_up_to_date() {
    for spec in ["examples/checkout/spec.md", "examples/checkout-en/spec.md"] {
        let o = rubicon(&["build", spec, "--check"]);
        assert_eq!(code(&o), 0, "{spec}: {}", String::from_utf8_lossy(&o.stderr));
    }
}

#[test]
fn gherkin_and_trace_scenes() {
    let g = stdout(&rubicon(&["emit", "examples/checkout/spec.md", "--to", "gherkin"]));
    assert!(g.contains("# language: ja"), "{g}");
    assert!(g.contains("ならば"), "{g}");
    snapshot("checkout.feature", &g);
    let t = stdout(&rubicon(&["emit", "examples/checkout/spec.md", "--to", "trace"]));
    assert!(t.contains("PAY-001"), "{t}");
    snapshot("checkout.trace.md", &t);
}

// ---- build / gate -------------------------------------------------------

#[test]
fn build_check_detects_drift() {
    let d = temp_dir("drift");
    copy_dir(&root().join("examples/checkout"), &d);
    assert_eq!(code(&rubicon_in(&d, &["build", "spec.md"])), 0);
    assert_eq!(code(&rubicon_in(&d, &["build", "spec.md", "--check"])), 0);
    let s = std::fs::read_to_string(d.join("spec.md")).unwrap().replace("500ms", "300ms");
    std::fs::write(d.join("spec.md"), s).unwrap();
    let o = rubicon_in(&d, &["build", "spec.md", "--check"]);
    assert_eq!(code(&o), 1);
    assert!(String::from_utf8_lossy(&o.stderr).contains("RB1002"));
}

#[test]
fn build_refuses_a_spec_whose_tables_do_not_prove() {
    let o = rubicon(&["build", "examples/broken/spec.md", "-o", "/dev/null"]);
    assert_eq!(code(&o), 2);
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.email=test@example.com", "-c", "user.name=test", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    assert!(ok, "git {args:?}");
}

#[test]
fn gate_passes_clean_code_and_blocks_floats() {
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let d = temp_dir("gate");
    copy_dir(&root().join("examples/checkout"), &d);
    git(&d, &["init", "-q"]);
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-qm", "init"]);
    let o = rubicon_in(&d, &["gate", "spec.md"]);
    assert_eq!(code(&o), 0, "{}\n{}", stdout(&o), String::from_utf8_lossy(&o.stderr));
    assert!(stdout(&o).contains("GATE PASSED"));

    std::fs::write(d.join("src/payments/fee.ts"), "export const fee = (x: string) => parseFloat(x);\n").unwrap();
    let o = rubicon_in(&d, &["gate", "spec.md", "--format", "agent"]);
    assert_eq!(code(&o), 1);
    let out = stdout(&o);
    assert!(out.contains("src/payments/fee.ts:1"), "{out}");
    assert!(out.contains("金額は整数の円で扱い"), "hint from the spec reaches the agent: {out}");
}

// ---- explain / init -----------------------------------------------------

#[test]
fn explain_known_and_unknown_rules() {
    let o = rubicon(&["explain", "RB0501"]);
    assert_eq!(code(&o), 0);
    assert!(stdout(&o).contains("Decision table not exhaustive"));
    assert_eq!(code(&rubicon(&["explain", "RB9999"])), 2);
}

#[test]
fn docs_rules_md_is_generated_from_the_catalogue() {
    let o = rubicon(&["explain", "--markdown"]);
    let on_disk = std::fs::read_to_string(root().join("docs/rules.md")).unwrap();
    assert_eq!(stdout(&o), on_disk, "run `rubicon explain --markdown > docs/rules.md`");
}

#[test]
fn every_emitted_code_is_documented() {
    let o = rubicon(&["check", "examples/broken/spec.md", "--format", "json"]);
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    for d in v["files"][0]["diagnostics"].as_array().unwrap() {
        let c = d["code"].as_str().unwrap();
        assert_eq!(code(&rubicon(&["explain", c])), 0, "{c} has no explanation");
    }
}

#[test]
fn init_writes_a_spec_that_passes() {
    for lang in ["ja", "en"] {
        let d = temp_dir(&format!("init-{lang}"));
        assert_eq!(code(&rubicon_in(&d, &["init", "--lang", lang])), 0);
        assert_eq!(code(&rubicon_in(&d, &["init", "--lang", lang])), 2, "refuses to overwrite");
        let o = rubicon_in(&d, &["check", "spec.md", "--no-formal"]);
        assert!(code(&o) == 0, "{}", stdout(&o));
    }
}

// ---- rule fixtures ------------------------------------------------------

/// `tests/fixtures/rules/RBxxxx.md` must trigger RBxxxx, and every rule in the
/// catalogue has such a fixture (except those only the CLI or meta-lang emit).
#[test]
fn every_rule_has_a_fixture_that_triggers_it() {
    let dir = root().join("tests/fixtures/rules");
    let mut fixtures: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().trim_end_matches(".md").to_string())
        .collect();
    fixtures.sort();
    for code in &fixtures {
        let rel = format!("tests/fixtures/rules/{code}.md");
        let o = rubicon(&["check", &rel, "--format", "json"]);
        let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
        let got: Vec<&str> = v["files"][0]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["code"].as_str().unwrap())
            .collect();
        assert!(got.contains(&code.as_str()), "{rel} should trigger {code}, got {got:?}");
    }
    let listed = stdout(&rubicon(&["explain"]));
    for line in listed.lines() {
        let code = line.split_whitespace().next().unwrap();
        if matches!(code, "RB0902" | "RB1002") {
            continue;
        }
        assert!(fixtures.iter().any(|f| f == code), "rule {code} has no fixture in tests/fixtures/rules/");
    }
}

/// The example spec in each README must pass, so the docs cannot rot.
#[test]
fn readme_examples_pass() {
    for readme in ["README.md", "README.ja.md"] {
        let text = std::fs::read_to_string(root().join(readme)).unwrap();
        let start = text.find("````markdown\n").expect("example block") + "````markdown\n".len();
        let end = start + text[start..].find("\n````").unwrap();
        let d = temp_dir(&format!("readme-{}", readme.replace('.', "-")));
        std::fs::write(d.join("spec.md"), format!("{}\n", &text[start..end])).unwrap();
        let o = rubicon_in(&d, &["check", "spec.md", "--strict"]);
        assert_eq!(code(&o), 0, "{readme} example: {}", stdout(&o));
        assert!(stdout(&o).contains("100%"), "{readme} example should be fully formalized: {}", stdout(&o));
    }
}
