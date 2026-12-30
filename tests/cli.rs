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
    for spec in [
        "examples/checkout/spec.md",
        "examples/checkout-en/spec.md",
        "examples/contract-bdd/spec.md",
        "examples/worker-loop/spec.md",
    ] {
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

// ---- Gherkin, MDG, Pickles, and Tag Expressions -------------------------

#[test]
fn mdg_and_pickle_compiler_with_tag_expressions() {
    let d = temp_dir("mdg");
    let mdg = r#"---
spec: billing-mdg
tier: standard
---

# Feature: Billing

## Background:
- Given the pricing catalog is loaded

## Rule: Plan fees

`@smoke` `@fees`
### Scenario Outline: Calculate fee for <plan>

- Given a merchant on <plan>
- When charging <amount> yen with payload:
  ```json
  {"plan": "<plan>", "amount": <amount>}
  ```
- Then the fee is <fee> yen

`@positive`
#### Examples: Standard tiers

| plan | amount | fee |
|---|---|---|
| Free | 500 | 0 |
| Free | 1000 | 50 |

`@wip`
#### Examples: Draft tier

| plan | amount | fee |
|---|---|---|
| Pro | 2000 | 0 |
"#;
    std::fs::write(d.join("billing.feature.md"), mdg).unwrap();

    // Check passes cleanly.
    let o = rubicon_in(&d, &["check", "billing.feature.md", "--strict"]);
    assert_eq!(code(&o), 0, "{}", stdout(&o));

    // Compile all pickles (3 rows expanded, background prepended, docstring substituted).
    let o = rubicon_in(&d, &["emit", "billing.feature.md", "--to", "pickles"]);
    assert_eq!(code(&o), 0, "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["schema"], "rubicon.pickles/v1");
    let pickles = v["pickles"].as_array().unwrap();
    assert_eq!(pickles.len(), 3);
    assert_eq!(pickles[0]["name"], "Calculate fee for Free");
    assert_eq!(pickles[0]["steps"][0]["text"], "the pricing catalog is loaded");
    assert_eq!(pickles[0]["steps"][2]["argument"]["kind"], "doc_string");
    assert!(pickles[0]["steps"][2]["argument"]["content"].as_str().unwrap().contains("\"amount\": 500"));

    // Determinism check (DET-001).
    let p2 = stdout(&rubicon_in(&d, &["emit", "billing.feature.md", "--to", "pickles"]));
    assert_eq!(stdout(&o), p2);

    // Filter with Cucumber tag expression (`@smoke and not @wip`).
    let o = rubicon_in(&d, &["emit", "billing.feature.md", "--to", "pickles", "--tags", "@smoke and not @wip"]);
    assert_eq!(code(&o), 0);
    let filtered: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(filtered["pickles"].as_array().unwrap().len(), 2);

    // Emit valid `.feature` with Rule, Background, Scenario Outline, DocString, Examples.
    let g = stdout(&rubicon_in(&d, &["emit", "billing.feature.md", "--to", "gherkin", "--tags", "not @wip"]));
    assert!(g.contains("Background:"), "{g}");
    assert!(g.contains("Rule: Plan fees"), "{g}");
    assert!(g.contains("Scenario Outline: Calculate fee for <plan>"), "{g}");
    assert!(g.contains("\"\"\"json"), "{g}");
    assert!(!g.contains("@wip"), "{g}");
}

#[test]
fn standalone_feature_file_multilingual_support() {
    let d = temp_dir("feature-file");
    let feature = r#"# language: ja
機能: 注文手数料
  背景:
    前提 加盟店が登録済みである

  @smoke
  シナリオアウトライン: <プラン> の手数料
    前提 加盟店が <プラン> プランである
    もし <金額> 円の決済を行う
    ならば 手数料は <手数料> 円になる

    例:
      | プラン | 金額 | 手数料 |
      | 無料   | 500  | 0      |
      | 無料   | 1000 | 50     |
"#;
    std::fs::write(d.join("fee.feature"), feature).unwrap();
    let o = rubicon_in(&d, &["check", "fee.feature", "--strict"]);
    assert_eq!(code(&o), 0, "{}", stdout(&o));

    let p = rubicon_in(&d, &["emit", "fee.feature", "--to", "pickles"]);
    assert_eq!(code(&p), 0);
    let v: serde_json::Value = serde_json::from_str(&stdout(&p)).unwrap();
    assert_eq!(v["language"], "ja");
    assert_eq!(v["pickles"].as_array().unwrap().len(), 2);
}

// ---- Specmatic × Gherkin Example Cross-Validation -----------------------

#[test]
fn example_cross_validation_catches_contradictions_and_respects_negative_tags() {
    let d = temp_dir("example-val");
    let spec = r#"---
spec: fee-check
---

# Fee contract

## Types

- Plan: Free | Pro | Team
- amount: 0..=10000

## Fees

- **FEE-001** Merchant fee MUST follow this table.

Decision table: fee

| plan | amount | → | fee |
|---|---|---|---|
| Free | 0..=999 | → | 0 |
| Free | >= 1000 | → | 50 |
| Pro | - | → | 0 |
| Team | - | → | 0 |

### Scenario Outline: Fee contract examples

- Given a merchant on <plan>
- When charging <amount> yen
- Then the fee is <fee> yen

`@positive`
#### Examples: Valid cases

| plan | amount | fee |
|---|---|---|
| Free | 999 | 0 |
| Free | 1000 | 50 |
| Pro | 5000 | 0 |

`@negative`
#### Examples: Out of bounds cases

| plan | amount | fee |
|---|---|---|
| Enterprise | 500 | 0 |
| Free | -1 | 0 |
"#;
    std::fs::write(d.join("valid.md"), spec).unwrap();
    let o = rubicon_in(&d, &["check", "valid.md", "--strict"]);
    assert_eq!(code(&o), 0, "valid examples + @negative should pass: {}", stdout(&o));

    // Break an example row so it contradicts the decision table.
    let bad = spec.replace("| Free | 1000 | 50 |", "| Free | 1000 | 0 |");
    std::fs::write(d.join("contradict.md"), bad).unwrap();
    let o = rubicon_in(&d, &["check", "contradict.md", "--format", "json"]);
    assert_eq!(code(&o), 1);
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    let codes: Vec<&str> = v["files"][0]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    assert!(codes.contains(&"RB0806"), "expected RB0806 in {codes:?}");

    // Machine transition contradiction check.
    let mspec = r#"# Order lifecycle

- **ORD-001** An order MUST follow these transitions.

Initial: Draft
Terminal: Shipped, Cancelled

| From | Event | To |
|---|---|---|
| Draft | submit | Paid |
| Paid | ship | Shipped |
| Draft | cancel | Cancelled |

### Scenario Outline: Order transitions

- Given order is in <from>
- When <event> occurs
- Then order moves to <to>

#### Examples:

| from | event | to |
|---|---|---|
| Cancelled | ship | Shipped |
"#;
    std::fs::write(d.join("machine_bad.md"), mspec).unwrap();
    let o = rubicon_in(&d, &["check", "machine_bad.md", "--format", "json"]);
    assert_eq!(code(&o), 1);
    assert!(stdout(&o).contains("RB0806"), "{}", stdout(&o));
}

// ---- Specmatic Generative BVA & Negative Test Vectors -------------------

#[test]
fn generative_vectors_and_synthesized_gherkin_round_trip() {
    let o = rubicon(&["emit", "examples/checkout-en/spec.md", "--to", "vectors"]);
    assert_eq!(code(&o), 0);
    let out = stdout(&o);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["schema"], "rubicon.vectors/v1");
    assert!(v["summary"]["boundary"].as_u64().unwrap() > 0);
    assert!(v["summary"]["negative"].as_u64().unwrap() > 0);
    assert_eq!(v["decisions"].as_array().unwrap().len(), 1);
    assert_eq!(v["machines"].as_array().unwrap().len(), 1);
    assert_eq!(v["constraints"].as_array().unwrap().len(), 1);

    // Deterministic output (DET-001).
    let out2 = stdout(&rubicon(&["emit", "examples/checkout-en/spec.md", "--to", "vectors"]));
    assert_eq!(out, out2);

    // `--only-positive` removes all negative vectors.
    let pos_o = rubicon(&["emit", "examples/checkout-en/spec.md", "--to", "vectors", "--only-positive"]);
    let pv: serde_json::Value = serde_json::from_str(&stdout(&pos_o)).unwrap();
    assert_eq!(pv["summary"]["negative"].as_u64().unwrap(), 0);

    // `--to gherkin --synthesize` generates valid `.feature` that passes `rubicon check --strict`!
    for example in ["examples/checkout-en/spec.md", "examples/checkout/spec.md"] {
        let syn = stdout(&rubicon(&["emit", example, "--to", "gherkin", "--synthesize"]));
        assert!(syn.contains("@generated"), "{syn}");
        assert!(syn.contains("@positive @boundary"), "{syn}");
        assert!(syn.contains("@negative"), "{syn}");
        let d = temp_dir(&format!("synth-roundtrip-{}", example.replace('/', "-")));
        std::fs::write(d.join("generated.feature"), &syn).unwrap();
        let chk = rubicon_in(&d, &["check", "generated.feature", "--strict"]);
        assert_eq!(
            code(&chk),
            0,
            "synthesized .feature for {example} must pass strict check:\n{syn}\n{}",
            stdout(&chk)
        );
    }
}

// ---- Specmatic Backward Compatibility (`rubicon compat`) ----------------

#[test]
fn compat_detects_breaking_and_non_breaking_changes() {
    let d = temp_dir("compat");
    let old_spec = std::fs::read_to_string(root().join("examples/checkout-en/spec.md")).unwrap();
    std::fs::write(d.join("v1.md"), &old_spec).unwrap();

    // 1. Identical spec is compatible.
    let o = rubicon_in(&d, &["compat", "v1.md", "v1.md"]);
    assert_eq!(code(&o), 0, "{}", stdout(&o));
    assert!(stdout(&o).contains("BACKWARD COMPATIBLE"));

    // 2. Additive non-breaking change (new input enum variant + wider range + new requirement).
    let compat_spec = old_spec
        .replace("- Plan: Free | Pro | Team", "- Plan: Free | Pro | Team | Enterprise")
        .replace("- amount: 0..=1000000", "- amount: 0..=5000000")
        .replace("| Team | - | → | 0 |", "| Team | - | → | 0 |\n| Enterprise | - | → | 0 |")
        + "\n- **AUD-001** Audit logs SHOULD be retained for 90 days.\n";
    std::fs::write(d.join("v2_ok.md"), &compat_spec).unwrap();
    let o = rubicon_in(&d, &["compat", "v1.md", "v2_ok.md", "--format", "json"]);
    assert_eq!(code(&o), 0, "{}", stdout(&o));
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["schema"], "rubicon.compat/v1");
    assert_eq!(v["compatible"], true);
    assert!(v["additive"].as_u64().unwrap() >= 3);

    // 3. Breaking changes: decision behavior changed (50 -> 100), enum variant removed,
    //    transition removed, constraint tightened (500ms -> 200ms).
    let broken_spec = old_spec
        .replace("- Plan: Free | Pro | Team", "- Plan: Free | Pro")
        .replace("| Free | >= 1000 | → | 50 |", "| Free | >= 1000 | → | 100 |")
        .replace("| Team | - | → | 0 |\n", "")
        .replace("    AwaitingPayment --> Cancelled : cancel\n", "")
        .replace("within 500 ms", "within 200 ms");
    std::fs::write(d.join("v2_break.md"), &broken_spec).unwrap();
    let o = rubicon_in(&d, &["compat", "v1.md", "v2_break.md", "--format", "json"]);
    assert_eq!(code(&o), 1, "{}", stdout(&o));
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["compatible"], false);
    let codes: Vec<&str> = v["changes"].as_array().unwrap().iter().map(|c| c["code"].as_str().unwrap()).collect();
    for want in ["BC0103", "BC0203", "BC0304", "BC0401"] {
        assert!(codes.contains(&want), "expected {want} in {codes:?}");
    }

    // Check markdown, agent, and github output formats.
    assert!(stdout(&rubicon_in(&d, &["compat", "v1.md", "v2_break.md", "--format", "markdown"])).contains("| BREAKING |"));
    assert!(stdout(&rubicon_in(&d, &["compat", "v1.md", "v2_break.md", "--format", "agent"])).contains("BREAKING"));
    assert!(stdout(&rubicon_in(&d, &["compat", "v1.md", "v2_break.md", "--format", "github"])).contains("::error "));

    // 4. Range-split breaking change inside an unchanged outer range (0..=999 split at 500).
    let split_spec = old_spec.replace("| Free | 0..=999 | → | 0 |", "| Free | 0..=499 | → | 0 |\n| Free | 500..=999 | → | 10 |");
    std::fs::write(d.join("v2_split.md"), &split_spec).unwrap();
    let o = rubicon_in(&d, &["compat", "v1.md", "v2_split.md"]);
    assert_eq!(code(&o), 1, "{}", stdout(&o));
    assert!(stdout(&o).contains("BC0203"), "{}", stdout(&o));
    assert!(stdout(&o).contains("amount=500"), "{}", stdout(&o));

    // 5. Git `--base HEAD` mode.
    if Command::new("git").arg("--version").output().is_ok() {
        let g = temp_dir("compat-git");
        std::fs::write(g.join("spec.md"), &old_spec).unwrap();
        git(&g, &["init", "-q"]);
        git(&g, &["add", "-A"]);
        git(&g, &["commit", "-qm", "v1"]);
        std::fs::write(g.join("spec.md"), &broken_spec).unwrap();
        let o = rubicon_in(&g, &["compat", "spec.md", "--base", "HEAD"]);
        assert_eq!(code(&o), 1, "{}", stdout(&o));
        assert!(stdout(&o).contains("BC0203"), "{}", stdout(&o));
    }
}

// ---- Worker Loop, Contract Lock, Pinning, Promote, Schedules, Ignore ----

#[test]
fn worker_loop_iterates_with_feedback_and_passes() {
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let d = temp_dir("loop-pass");
    std::fs::create_dir_all(d.join("src")).unwrap();
    std::fs::write(d.join("src/fee.ts"), "export const fee = (x: string) => parseFloat(x);\n").unwrap();
    let spec = r#"---
spec: loop-demo
tier: standard
coverage: 100
worker: sh worker.sh
worker_prompt: Implement integer yen fees without floating point.
max_iterations: 4
stuck_threshold: 2
---

# Loop demo

- **PAY-001** Amounts MUST NOT use floating point.
  - Verify: `files "src/**/*.ts" must not contain /parseFloat/`
  - Hint: use integer arithmetic instead of parseFloat
"#;
    std::fs::write(d.join("spec.md"), spec).unwrap();
    let worker_script = r#"#!/bin/sh
if [ "$RUBICON_WORKER_ITERATION" = "1" ]; then
  exit 0
fi
echo "$RUBICON_WORKER_PROMPT" > prompt-seen.txt
cp "$RUBICON_WORKER_FAILURES_FILE" failures-seen.json
printf 'export const fee = (x: number) => x * 50;\n' > src/fee.ts
"#;
    std::fs::write(d.join("worker.sh"), worker_script).unwrap();
    assert_eq!(code(&rubicon_in(&d, &["build", "spec.md"])), 0);
    git(&d, &["init", "-q"]);
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-qm", "init"]);

    let o = rubicon_in(&d, &["loop", "spec.md", "--format", "jsonl"]);
    assert_eq!(code(&o), 0, "{}\n{}", stdout(&o), String::from_utf8_lossy(&o.stderr));
    let out = stdout(&o);
    let events: Vec<serde_json::Value> = out.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(events.first().unwrap()["type"], "spec_start");
    assert_eq!(events.last().unwrap()["type"], "loop_done");
    assert_eq!(events.last().unwrap()["passed"], true);
    assert!(events.last().unwrap()["state"].as_str().unwrap().contains("2 iteration"));

    let prompt_seen = std::fs::read_to_string(d.join("prompt-seen.txt")).unwrap();
    assert!(prompt_seen.contains("Previous failures (iteration 2)"), "{prompt_seen}");
    let failures_seen: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(d.join("failures-seen.json")).unwrap()).unwrap();
    assert_eq!(failures_seen.as_array().unwrap().len(), 1);
}

#[test]
fn worker_loop_detects_stuck_and_max_iterations() {
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let d = temp_dir("loop-stuck");
    std::fs::create_dir_all(d.join("src")).unwrap();
    std::fs::write(d.join("src/fee.ts"), "export const x = parseFloat('1');\n").unwrap();
    let spec = r#"---
spec: stuck-demo
tier: standard
coverage: 100
worker: "true"
max_iterations: 5
stuck_threshold: 2
---

# Stuck demo

- **PAY-001** Amounts MUST NOT use floating point.
  - Verify: `files "src/**/*.ts" must not contain /parseFloat/`
"#;
    std::fs::write(d.join("spec.md"), spec).unwrap();
    assert_eq!(code(&rubicon_in(&d, &["build", "spec.md"])), 0);
    git(&d, &["init", "-q"]);
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-qm", "init"]);

    let o = rubicon_in(&d, &["loop", "spec.md", "--format", "json"]);
    assert_eq!(code(&o), 1, "{}", stdout(&o));
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["passed"], false);
    assert_eq!(v["state"]["kind"], "stuck");
    assert_eq!(v["state"]["iterations"], 2);

    let o2 = rubicon_in(&d, &["loop", "spec.md", "--max-iterations", "2", "--stuck-threshold", "5", "--format", "json"]);
    assert_eq!(code(&o2), 1, "{}", stdout(&o2));
    let v2: serde_json::Value = serde_json::from_str(&stdout(&o2)).unwrap();
    assert_eq!(v2["state"]["kind"], "max_iterations_reached");
    assert_eq!(v2["state"]["iterations"], 2);
}

#[test]
fn worker_loop_aborts_on_contract_lock_or_spec_tampering() {
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let d = temp_dir("loop-tamper");
    std::fs::create_dir_all(d.join("tests")).unwrap();
    std::fs::write(d.join("tests/contract.test.ts"), "// PAY-001\nexpect(fee(1000)).toBe(50);\n").unwrap();
    let spec = r#"---
spec: tamper-demo
tier: standard
coverage: 100
---

# Tamper demo

- **PAY-001** Checkout fees MUST remain tested.
  - Trace: `tests/**`
  - Lock: `tests/*.ts`
"#;
    std::fs::write(d.join("spec.md"), spec).unwrap();
    assert_eq!(code(&rubicon_in(&d, &["build", "spec.md"])), 0);
    assert_eq!(code(&rubicon_in(&d, &["lock", "spec.md"])), 0);
    git(&d, &["init", "-q"]);
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-qm", "init"]);

    // Malicious worker edits locked test file AND deletes rubicon.lock on disk!
    // In-memory lock snapshot MUST still catch the tampering and exit with code 2.
    let tamper_cmd = "printf '// PAY-001 tampered\\n' > tests/contract.test.ts && rm -f rubicon.lock";
    let o = rubicon_in(&d, &["loop", "spec.md", "--worker", tamper_cmd, "--format", "json"]);
    assert_eq!(code(&o), 2, "{}\n{}", stdout(&o), String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["state"]["kind"], "integrity_violation");
    assert!(v["state"]["reason"].as_str().unwrap().contains("contract lock violation"));
}

#[test]
fn contract_lock_is_deterministic_and_verifies_files_and_theorems() {
    let d = temp_dir("lock-det");
    std::fs::create_dir_all(d.join("tests")).unwrap();
    std::fs::create_dir_all(d.join("Proofs")).unwrap();
    std::fs::write(d.join("tests/a.rs"), "// A-001\n").unwrap();
    std::fs::write(d.join("Proofs/Term.lean"), "theorem ok (n : Nat) : n = n := by\n  sorry\n").unwrap();
    let spec = r#"---
spec: lock-demo
tier: standard
coverage: 100
---

# Lock demo

- **A-001** The loop MUST terminate.
  - Lock: `tests/*.rs`
  - Proof: `lean4 Proofs.Term.ok`
"#;
    std::fs::write(d.join("spec.md"), spec).unwrap();

    // Generate twice -> byte-identical rubicon.lock!
    assert_eq!(code(&rubicon_in(&d, &["lock", "spec.md"])), 0);
    let first = std::fs::read_to_string(d.join("rubicon.lock")).unwrap();
    assert_eq!(code(&rubicon_in(&d, &["lock", "spec.md"])), 0);
    let second = std::fs::read_to_string(d.join("rubicon.lock")).unwrap();
    assert_eq!(first, second);
    assert!(first.contains("theorem:Proofs.Term.ok"), "{first}");

    // `rubicon lock --check` passes cleanly.
    assert_eq!(code(&rubicon_in(&d, &["lock", "--check"])), 0);

    // Filling in the Lean proof body keeps the theorem statement lock valid!
    std::fs::write(d.join("Proofs/Term.lean"), "theorem ok (n : Nat) : n = n := by\n  rfl\n").unwrap();
    assert_eq!(code(&rubicon_in(&d, &["lock", "--check"])), 0);

    // Weakening the Lean theorem statement fails `rubicon lock --check`!
    std::fs::write(d.join("Proofs/Term.lean"), "theorem ok (n : Nat) : True := by\n  trivial\n").unwrap();
    let bad = rubicon_in(&d, &["lock", "--check", "--format", "json"]);
    assert_eq!(code(&bad), 1, "{}", stdout(&bad));
    assert!(stdout(&bad).contains("theorem statement changed"));
}

#[test]
fn git_pin_rejects_uncommitted_and_untracked_specs() {
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let d = temp_dir("pin");
    let spec = "# Pin demo\n\n- **A-001** Values MUST be positive.\n  - Trace: `tests/**`\n";
    std::fs::write(d.join("spec.md"), spec).unwrap();
    git(&d, &["init", "-q"]);

    let o1 = rubicon_in(&d, &["check", "spec.md", "--pin"]);
    assert_eq!(code(&o1), 2);
    assert!(String::from_utf8_lossy(&o1.stderr).contains("not tracked by git"));

    git(&d, &["add", "spec.md"]);
    git(&d, &["commit", "-qm", "commit spec"]);
    let o2 = rubicon_in(&d, &["check", "spec.md", "--pin"]);
    assert_eq!(code(&o2), 0, "{}", stdout(&o2));

    std::fs::write(d.join("spec.md"), format!("{spec}\n<!-- dirty -->\n")).unwrap();
    let o3 = rubicon_in(&d, &["check", "spec.md", "--pin"]);
    assert_eq!(code(&o3), 2);
    assert!(String::from_utf8_lossy(&o3.stderr).contains("uncommitted changes"));
}

#[test]
fn promote_strips_worker_keys_and_archives_original() {
    let d = temp_dir("promote");
    let spec = r#"---
spec: promo-demo
tier: standard
worker: ./agent.sh
worker_prompt: Implement feature
max_iterations: 8
stuck_threshold: 3
coverage: 100
---

# Promo demo

- **A-001** Output MUST be deterministic.
  - Verify: `files "src/**" must not contain /Math\.random/`
"#;
    std::fs::write(d.join("task.spec.md"), spec).unwrap();

    let o = rubicon_in(&d, &["promote", "task.spec.md", "--output", "ci.spec.md", "--archive", "--format", "json"]);
    assert_eq!(code(&o), 0, "{}\n{}", stdout(&o), String::from_utf8_lossy(&o.stderr));
    assert!(!d.join("task.spec.md").exists());
    assert!(d.join("archive/task.spec.md").exists());
    let promoted = std::fs::read_to_string(d.join("ci.spec.md")).unwrap();
    assert!(!promoted.contains("worker:"));
    assert!(!promoted.contains("max_iterations:"));
    assert!(promoted.contains("coverage: 100"));
    assert!(promoted.contains("**A-001**"));

    assert_eq!(code(&rubicon_in(&d, &["promote", "ci.spec.md"])), 2);
}

#[test]
fn schedules_explicit_skips_property_review_and_human_criteria() {
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let d = temp_dir("schedules");
    let spec = r#"---
spec: spectrum-demo
tier: standard
review_command: sh review.sh
---

# Verification spectrum

- **PROP-001** Invariants MUST hold on random inputs.
  - Property: `sh -c "exit 0"`
- **SKIP-001** Legacy check MUST be tracked explicitly.
  - Property: `sh -c "exit 1"`
  - Skip: deferred to v2 migration (#99)
- **REV-001** Architecture MUST follow clean boundaries.
  - Review: Check module boundaries and error handling.
- **HUM-001** Responsive layout MUST look balanced on mobile.
  - Human: Open preview at 375px width and inspect spacing.
"#;
    std::fs::write(d.join("spec.md"), spec).unwrap();
    std::fs::write(
        d.join("review.sh"),
        "#!/bin/sh\necho 'Looks solid.'\necho '```json'\necho '{\"pass\": true}'\necho '```'\n",
    )
    .unwrap();
    assert_eq!(code(&rubicon_in(&d, &["build", "spec.md"])), 0);
    git(&d, &["init", "-q"]);
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-qm", "init"]);

    let auto_out = rubicon_in(&d, &["gate", "spec.md", "--auto", "--format", "jsonl"]);
    assert_eq!(code(&auto_out), 0, "{}\n{}", stdout(&auto_out), String::from_utf8_lossy(&auto_out.stderr));
    let auto_str = stdout(&auto_out);
    assert!(auto_str.contains("\"requirement\":\"PROP-001\""), "{auto_str}");
    assert!(auto_str.contains("\"result\":\"skipped\""), "{auto_str}");
    assert!(!auto_str.contains("\"requirement\":\"REV-001\""), "{auto_str}");
    assert!(!auto_str.contains("\"requirement\":\"HUM-001\""), "{auto_str}");

    let ext_out = rubicon_in(&d, &["gate", "spec.md", "--extended", "--format", "jsonl"]);
    assert_eq!(code(&ext_out), 0, "{}\n{}", stdout(&ext_out), String::from_utf8_lossy(&ext_out.stderr));
    assert!(stdout(&ext_out).contains("\"requirement\":\"REV-001\""));
    assert!(!stdout(&ext_out).contains("\"requirement\":\"HUM-001\""));

    let full_out = rubicon_in(&d, &["gate", "spec.md", "--full", "--format", "jsonl"]);
    assert_eq!(code(&full_out), 1, "{}", stdout(&full_out));
    assert!(stdout(&full_out).contains("non-interactive context"), "{}", stdout(&full_out));

    // `CI=true` with no schedule flag auto-selects `--auto` (skips heavy & manual).
    let ci_out = Command::new(env!("CARGO_BIN_EXE_rubicon"))
        .args(["gate", "spec.md", "--format", "jsonl"])
        .current_dir(&d)
        .env("NO_COLOR", "1")
        .env("CI", "true")
        .env_remove("LANG")
        .output()
        .expect("run rubicon with CI=true");
    assert_eq!(code(&ci_out), 0, "{}", stdout(&ci_out));
    assert!(!stdout(&ci_out).contains("\"requirement\":\"REV-001\""));
    assert!(!stdout(&ci_out).contains("\"requirement\":\"HUM-001\""));
}

#[test]
fn rubiconignore_excludes_and_negates_specs_during_discovery() {
    let d = temp_dir("ignore");
    std::fs::create_dir_all(d.join("specs/archive")).unwrap();
    std::fs::write(d.join(".rubiconignore"), "archive\n*.draft.md\n!important.draft.md\n").unwrap();
    std::fs::write(d.join("specs/active.md"), "# Active\n").unwrap();
    std::fs::write(d.join("specs/old.draft.md"), "# Old\n").unwrap();
    std::fs::write(d.join("specs/important.draft.md"), "# Important\n").unwrap();
    std::fs::write(d.join("specs/archive/legacy.md"), "# Legacy\n").unwrap();

    let o = rubicon_in(&d, &["check", "--format", "json"]);
    let v: serde_json::Value = serde_json::from_str(&stdout(&o)).unwrap();
    let paths: Vec<&str> = v["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["specs/active.md", "specs/important.draft.md"]);

    let jl = rubicon_in(&d, &["check", "--format", "jsonl"]);
    assert_eq!(code(&jl), 0);
    let lines: Vec<serde_json::Value> = stdout(&jl).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert!(lines.iter().any(|l| l["type"] == "spec_start"));
    assert!(lines.iter().any(|l| l["type"] == "spec_done"));
}

// ---- Requirements against models, undefined events, mutation -------------

const ORDERS: &str = "
Initial: Draft
Terminal: Shipped

| From | Event | To |
|---|---|---|
| Draft | submit | Waiting |
| Waiting | pay | Paid |
| Waiting | cancel | Cancelled |
| Cancelled | reopen | Waiting |
| Paid | ship | Shipped |
";

const FEES: &str = "
| plan | amount (0..=10000) | → | fee |
|---|---|---|---|
| Free | 0..=999 | → | 0 |
| Free | >= 1000 | → | 50 |
| Pro | - | → | 0 |
";

/// `(verification of A-002, codes at error or warning level)` for a spec whose
/// second requirement is `sentence`.
fn decide(dir: &Path, sentence: &str, model: &str) -> (String, Vec<String>) {
    let spec = format!("# Spec\n\n- **A-001** The value MUST follow this table.\n- **A-002** {sentence}\n{model}");
    std::fs::write(dir.join("spec.md"), spec).unwrap();
    let ir: serde_json::Value = serde_json::from_str(&stdout(&rubicon_in(dir, &["emit", "spec.md", "--to", "ir"]))).unwrap();
    assert_eq!(ir["requirements"][0]["verification"], "proved", "the table belongs to A-001: {sentence}");
    let rep: serde_json::Value = serde_json::from_str(&stdout(&rubicon_in(dir, &["check", "spec.md", "--format", "json"]))).unwrap();
    let codes = rep["files"][0]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] != "note")
        .map(|d| d["code"].as_str().unwrap().to_string())
        .collect();
    (ir["requirements"][1]["verification"].as_str().unwrap().to_string(), codes)
}

#[test]
fn requirements_are_decided_against_state_machines() {
    let d = temp_dir("claims-machine");
    for violated in [
        "A Cancelled order MUST NOT become Shipped.",
        "An order MUST NOT move from `Cancelled` to `Shipped`.",
        "Once Cancelled, an order MUST NOT become Shipped.",
        "Cancelled の注文は Shipped になってはならない。",
        "注文は Cancelled から Shipped へ遷移してはならない。",
    ] {
        assert_eq!(decide(&d, violated, ORDERS), ("none".into(), vec!["RB0605".into()]), "{violated}");
    }
    let o = stdout(&rubicon_in(&d, &["check", "spec.md"]));
    assert!(o.contains("Cancelled --reopen--> Waiting --pay--> Paid --ship--> Shipped"), "{o}");
    for proved in [
        "A Shipped order MUST NOT return to Draft.",
        "A Cancelled order MUST NOT directly become Shipped.",
        "Cancelled の注文は直接 Shipped になってはならない。",
        "Paid になった注文は、Draft に戻ってはならない。",
    ] {
        assert_eq!(decide(&d, proved, ORDERS), ("proved".into(), vec![]), "{proved}");
    }
    // Anything that does not fit the form is neither proved nor reported.
    for unknown in [
        "A Cancelled order MUST NOT be refunded twice.",
        "A Cancelled order MUST NOT become Shipped unless an admin approves.",
        "A Cancelled order MUST NOT become Shipped. However, an admin may ship it.",
        "A Cancelled VIP order MUST NOT become Shipped.",
        "管理者が承認しない限り、Cancelled の注文は Shipped になってはならない。",
        "An order MUST be archived after a year.",
    ] {
        assert_eq!(decide(&d, unknown, ORDERS), ("none".into(), vec![]), "{unknown}");
    }
}

#[test]
fn a_path_through_a_guard_is_undecided() {
    let d = temp_dir("claims-guard");
    let model = "
Initial: Open
Terminal: Closed
Otherwise: reject

| From | Event | To | Guard |
|---|---|---|---|
| Open | close | Closed | paid |
| Open | hold | Held | |
| Held | release | Open | |
";
    assert_eq!(decide(&d, "A Held case MUST NOT become Closed.", model), ("none".into(), vec![]));
    let o = stdout(&rubicon_in(&d, &["check", "spec.md"]));
    assert!(
        o.contains("note[RB0605]") && o.contains("Held --release--> Open --close [paid]--> Closed"),
        "{o}"
    );
}

#[test]
fn requirements_are_decided_against_decision_tables() {
    let d = temp_dir("claims-table");
    for violated in [
        "The fee MUST be at most 40.",
        "The fee MUST be less than 50.",
        "fee は最大 40 とする。",
        "fee は 40 円を超えてはならない。",
    ] {
        assert_eq!(decide(&d, violated, FEES), ("none".into(), vec!["RB0508".into()]), "{violated}");
    }
    let o = stdout(&rubicon_in(&d, &["check", "spec.md"]));
    assert!(o.contains("(plan: Free, amount: >= 1000) → fee 50"), "{o}");
    // The gate cannot be built from a spec that contradicts itself.
    assert_eq!(code(&rubicon_in(&d, &["build", "spec.md"])), 2);
    for proved in [
        "The fee MUST NOT exceed 50.",
        "The fee MUST be between 0 and 50.",
        "fee は 0 以上でなければならない。",
    ] {
        assert_eq!(decide(&d, proved, FEES), ("proved".into(), vec![]), "{proved}");
    }
    for unknown in [
        "The fee MUST be at most 40 for Pro users.",
        "Pro の fee は最大 40 とする。",
        "The fee MUST be charged within 3 days.",
    ] {
        assert_eq!(decide(&d, unknown, FEES), ("none".into(), vec![]), "{unknown}");
    }
}

#[test]
fn undefined_events_are_listed_until_otherwise_closes_them() {
    let d = temp_dir("otherwise");
    let spec = |decl: &str| format!("# Spec\n\n- **A-001** An Order MUST move only along these transitions.\n\n{decl}\n{ORDERS}");
    std::fs::write(d.join("spec.md"), spec("")).unwrap();
    let o = rubicon_in(&d, &["check", "spec.md", "--strict"]);
    assert_eq!(code(&o), 0, "a note never fails: {}", stdout(&o));
    assert!(stdout(&o).contains("note[RB0608]: 15 state and event combinations") && stdout(&o).contains("Draft × pay"));
    assert!(!stdout(&o).contains("Shipped ×"), "terminal states are complete");
    for (decl, expect) in [("Otherwise: reject", "reject"), ("それ以外: 無視", "ignore")] {
        std::fs::write(d.join("spec.md"), spec(decl)).unwrap();
        assert!(!stdout(&rubicon_in(&d, &["check", "spec.md"])).contains("RB0608"), "{decl}");
        let v: serde_json::Value = serde_json::from_str(&stdout(&rubicon_in(&d, &["emit", "spec.md", "--to", "vectors"]))).unwrap();
        let negative = v["machines"][0]["vectors"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|x| x["kind"] == "negative")
            .collect::<Vec<_>>();
        assert!(!negative.is_empty() && negative.iter().all(|x| x["expect"] == expect), "{decl}");
    }
}

const SHOP: &str = "# Shop

- **FEE-001** The fee MUST follow this decision table.
  - Bind: `cli \"sh fee.sh {plan} {amount}\"`

| plan | amount (0..=10000) | → | fee |
|---|---|---|---|
| Free | 0..=999 | → | 0 |
| Free | >= 1000 | → | 50 |
| Pro | - | → | 0 |

## Tier

- **TIER-001** The tier MUST follow this decision table.
- **TIER-002** The tier MUST be at most 2.

| points (0..=10000) | → | tier |
|---|---|---|
| 0..=99 | → | 1 |
| >= 100 | → | 2 |

## Orders

- **ORD-001** An Order MUST move only along these transitions.
  - Bind: `json \"sh order.sh\"`

Initial: Draft
Terminal: Shipped, Cancelled
Otherwise: reject

| From | Event | To |
|---|---|---|
| Draft | submit | Waiting |
| Draft | cancel | Cancelled |
| Waiting | cancel | Cancelled |
| Waiting | ship | Shipped |
";

const FEE_SH: &str = "[ \"$1\" = Free ] && [ \"$2\" -ge 1000 ] && echo 50 || echo 0\n";

const ORDER_SH: &str = r#"s=Draft
out=""
for a in $(grep -o '"action":"[a-z]*"' | cut -d'"' -f4); do
  ok=true
  case "$s/$a" in
    Draft/submit) s=Waiting ;;
    Draft/cancel | Waiting/cancel) s=Cancelled ;;
    Waiting/ship) s=Shipped ;;
    *) ok=false ;;
  esac
  out="$out${out:+,}{\"ok\":$ok,\"state\":{\"status\":\"$s\"}}"
done
echo "{\"steps\":[$out]}"
"#;

fn mutate_json(dir: &Path, args: &[&str]) -> (i32, serde_json::Value) {
    let mut all = vec!["mutate", "spec.md", "--format", "json"];
    all.extend(args);
    let o = rubicon_in(dir, &all);
    (code(&o), serde_json::from_str(&stdout(&o)).unwrap())
}

#[test]
fn mutate_reports_the_changes_no_check_notices() {
    let d = temp_dir("mutate");
    for (f, text) in [("spec.md", SHOP), ("fee.sh", FEE_SH), ("order.sh", ORDER_SH)] {
        std::fs::write(d.join(f), text).unwrap();
    }
    let (exit, v) = mutate_json(&d, &[]);
    assert_eq!(exit, 1);
    assert_eq!(v["schema"], "rubicon.mutate/v1");
    let of = |id: &str| {
        v["mutants"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["requirement"] == id)
            .cloned()
            .collect::<Vec<_>>()
    };
    // Both bound models are fully tested: 1 boundary + 3 outputs, 4 transitions.
    for id in ["FEE-001", "ORD-001"] {
        assert_eq!(of(id).len(), 4, "{id}: {v:#}");
        assert!(of(id).iter().all(|m| m["caught_by"] == "bind"), "{id}: {v:#}");
    }
    // The unbound table: TIER-002 notices the tier 3, nothing notices the rest.
    let tier = of("TIER-001");
    let survived: Vec<&serde_json::Value> = tier.iter().filter(|m| m["survived"] == true).collect();
    assert_eq!((tier.len(), survived.len()), (3, 2), "{v:#}");
    assert!(tier.iter().any(|m| m["caught_by"] == "claim" && m["claim"] == "TIER-002"));
    let boundary = survived.iter().find(|m| m["kind"] == "boundary").unwrap();
    assert_eq!((&boundary["before"], &boundary["after"]), (&"points >= 100".into(), &"points >= 101".into()));
    assert_eq!(boundary["witness"], "(points: 100)");

    let text = stdout(&rubicon_in(&d, &["mutate", "spec.md"]));
    assert!(text.contains("survived: TIER-001 row 1  1 → 2   no check fails"), "{text}");
    assert_eq!(text, stdout(&rubicon_in(&d, &["mutate", "spec.md"])), "deterministic");
    assert_eq!(std::fs::read_to_string(d.join("spec.md")).unwrap(), SHOP, "the spec is not touched");
    assert!(!d.join("spec.meta").exists(), "no gate is written");

    let (exit, v) = mutate_json(&d, &["--only", "FEE-001"]);
    assert_eq!((exit, v["summary"]["mutants"].as_u64()), (0, Some(4)));
    assert_eq!(code(&rubicon_in(&d, &["mutate", "spec.md", "--only", "NOPE-1"])), 2);
}

/// The verdict on a mutant is computed, not run. Check it against the real
/// thing: an implementation that behaves like the mutant has to fail the gate.
#[test]
fn mutate_verdicts_agree_with_the_real_gate() {
    let d = temp_dir("mutate-truth");
    for (f, text) in [("spec.md", SHOP), ("fee.sh", FEE_SH), ("order.sh", ORDER_SH)] {
        std::fs::write(d.join(f), text).unwrap();
    }
    let gate = || code(&rubicon_in(&d, &["gate", "spec.md", "--allow-ruler-changes"]));
    git(&d, &["init", "-q"]);
    git(&d, &["add", "."]);
    git(&d, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "init"]);
    assert_eq!(gate(), 0, "the unmodified implementation passes");
    for (file, from, to) in [
        ("fee.sh", "-ge 1000", "-ge 1001"),
        ("fee.sh", "echo 50", "echo 51"),
        ("order.sh", "Draft/cancel | Waiting/cancel", "Waiting/cancel"),
        ("order.sh", "Waiting/ship", "Nowhere/ship"),
    ] {
        let good = std::fs::read_to_string(d.join(file)).unwrap();
        std::fs::write(d.join(file), good.replace(from, to)).unwrap();
        assert_eq!(gate(), 1, "{from} → {to}");
        let (exit, v) = mutate_json(&d, &[]);
        assert_eq!(exit, 1);
        assert!(
            !v["baseline_failures"].as_array().unwrap().is_empty(),
            "mutate stops when the implementation is wrong"
        );
        std::fs::write(d.join(file), good).unwrap();
    }
}

#[test]
fn mutate_handles_first_match_tables_and_computed_outputs() {
    let d = temp_dir("mutate-first-match");
    let spec = "# Shop

- **FEE-001** The fee MUST follow this decision table.
  - Bind: `cli \"sh fee.sh {amount} {vip}\"`

Policy: first match

| amount (0..=10000) | vip | → | fee |
|---|---|---|---|
| >= 5000 | - | → | 0 |
| >= 1000 | true | → | `amount / 100` |
| - | - | → | 50 |
";
    std::fs::write(d.join("spec.md"), spec).unwrap();
    let sh = "if [ $1 -ge 5000 ]; then echo 0; elif [ $1 -ge 1000 ] && [ $2 = true ]; then echo $(($1 / 100)); else echo 50; fi\n";
    std::fs::write(d.join("fee.sh"), sh).unwrap();
    let (exit, v) = mutate_json(&d, &[]);
    let kinds: Vec<&str> = v["mutants"].as_array().unwrap().iter().map(|m| m["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds.iter().filter(|k| **k == "boundary").count(), 2, "{v:#}");
    assert_eq!(kinds.iter().filter(|k| **k == "output").count(), 3, "{v:#}");
    assert_eq!((exit, v["summary"]["caught_by"]["bind"].as_u64()), (0, Some(5)), "{v:#}");
}
