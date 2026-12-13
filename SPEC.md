---
spec: rubicon
title: rubicon specification
tier: standard
coverage: 100
gate: gate.meta
---

# rubicon specification

rubicon is specified by this Markdown file. `rubicon gate SPEC.md` compiles it into
[gate.meta](gate.meta) and runs it, and CI runs nothing else.

## Glossary

| Term | Definition |
|---|---|
| Gate | The meta-lang program generated from a spec, run by `rubicon gate` |
| IR | The JSON form of a spec, schema `rubicon.spec/v1` |
| Finding | One diagnostic with a rule code, a file and a line |

## Determinism

- **DET-001** The IR and the Gate MUST be byte-identical for the same Markdown, on every run.
  - Rationale: a gate that changes on its own cannot be trusted to judge anything
  - Verify: `run "cargo test --quiet --test cli -- ir_is_deterministic crlf_and_lf_give_the_same_findings" timeout 10m`
- **DET-002** rubicon MUST NOT open network connections or call language models.
  - Verify: `files "src/**/*.rs" must not contain /reqwest|ureq|hyper::|TcpStream|UdpSocket|anthropic|openai/`
  - Hint: rubicon reads files and writes text; anything else belongs in another tool

## Exit codes

- **EXIT-001** `rubicon check` MUST exit with the code in this table.
  - Bind: `cli "sh scripts/exit-code.sh {errors} {warnings} {strict}"`

Decision table: exit

| errors | warnings | strict | → | exit |
|---|---|---|---|---|
| true | - | - | → | 1 |
| false | true | true | → | 1 |
| false | true | false | → | 0 |
| false | false | - | → | 0 |

- **EXIT-002** A missing file or an unknown option MUST exit with code 2.
  - Verify: `run "cargo test --quiet --test cli missing_file_is_a_usage_error" timeout 10m`

## Rules

- **RULE-001** Every rule MUST have a fixture in `tests/fixtures/rules/` that triggers it.
  - Verify: `run "cargo test --quiet --test cli every_rule_has_a_fixture_that_triggers_it" timeout 10m`
- **RULE-002** `docs/rules.md` MUST match the rule catalogue in the binary.
  - Verify: `run "cargo test --quiet --test cli docs_rules_md_is_generated_from_the_catalogue" timeout 10m`
  - Hint: run `cargo run -- explain --markdown > docs/rules.md`
- **RULE-003** The example specs in both READMEs MUST pass `rubicon check --strict`.
  - Verify: `run "cargo test --quiet --test cli readme_examples_pass" timeout 10m`

## Scenarios and contracts

- **GHERK-001** Markdown-with-Gherkin (MDG), `.feature` files, Pickles compilation, and Cucumber tag expressions MUST be supported deterministically.
  - Verify: `run "cargo test --quiet --test cli -- mdg_and_pickle_compiler_with_tag_expressions standalone_feature_file_multilingual_support" timeout 10m`
- **GHERK-002** Concrete `Examples:` rows MUST be cross-validated against decision tables, state machines and declared types.
  - Verify: `run "cargo test --quiet --test cli example_cross_validation_catches_contradictions_and_respects_negative_tags" timeout 10m`
- **VEC-001** Generative positive, boundary and negative test vectors MUST round-trip into valid Gherkin and remain deterministic.
  - Verify: `run "cargo test --quiet --test cli generative_vectors_and_synthesized_gherkin_round_trip" timeout 10m`
- **COMPAT-001** `rubicon compat` MUST detect breaking contract changes and accept additive backward-compatible changes.
  - Verify: `run "cargo test --quiet --test cli compat_detects_breaking_and_non_breaking_changes" timeout 10m`

## Examples

- **EX-001** The committed Gates of the examples MUST match their specs.
  - Verify: `run "cargo run --quiet -- build examples/checkout/spec.md --check" timeout 5m`
  - Verify: `run "cargo run --quiet -- build examples/checkout-en/spec.md --check" timeout 5m`
  - Verify: `run "cargo run --quiet -- build examples/contract-bdd/spec.md --check" timeout 5m`
  - Hint: run `rubicon build` on the example and commit the result
- **EX-002** The flawed examples MUST fail with findings.
  - Verify: `run "cargo run --quiet -- check examples/broken/spec.md" timeout 5m expect exit 1`
  - Verify: `run "cargo run --quiet -- check examples/broken-en/spec.md" timeout 5m expect exit 1`

## Code quality

- **CQ-001** The code MUST be formatted with rustfmt.
  - Verify: `run "cargo fmt --all -- --check" timeout 2m`
  - Hint: run `cargo fmt`
- **CQ-002** Clippy MUST report no warnings.
  - Verify: `run "cargo clippy --all-targets --quiet -- -D warnings" timeout 10m`
- **CQ-003** All unit and end-to-end tests MUST pass.
  - Verify: `run "cargo test --quiet" timeout 15m`
