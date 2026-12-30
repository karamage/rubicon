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

## Requirements against models

- **CLAIM-001** A requirement that forbids a state or bounds an output MUST be decided against the state machine or decision table, with a counterexample on violation.
  - Verify: `run "cargo test --quiet --test cli requirements_are_decided_against" timeout 10m`
- **CLAIM-002** A requirement whose sentence rubicon does not recognize MUST NOT count as proved.
  - Verify: `run "cargo test --quiet --test cli requirements_are_decided_against" timeout 10m`
- **EVENT-001** State and event combinations with no transition MUST be listed until an `Otherwise:` declaration closes them.
  - Verify: `run "cargo test --quiet --test cli undefined_events_are_listed_until_otherwise_closes_them" timeout 10m`
- **MUT-001** `rubicon mutate` MUST report every change to a table or state machine that no check notices.
  - Verify: `run "cargo test --quiet --test cli mutate_" timeout 10m`

## Worker loop, contract locks, and verification spectrum

- **LOOP-001** The worker-loop orchestrator MUST move only along these state transitions, with absorbing terminal states and no skipped verification.
  - Verify: `run "cargo test --quiet --lib state_machine::" timeout 10m`

```mermaid
stateDiagram-v2
    [*] --> Ready
    Ready --> WorkerRunning : start
    Ready --> IntegrityViolation : tamper
    WorkerRunning --> Verifying : worker_done
    WorkerRunning --> IntegrityViolation : tamper
    Verifying --> Passed : all_passed
    Verifying --> WorkerRunning : retry
    Verifying --> Stuck : stuck
    Verifying --> MaxIterationsReached : max_iterations
    Verifying --> IntegrityViolation : tamper
    Passed --> [*]
    Stuck --> [*]
    MaxIterationsReached --> [*]
    IntegrityViolation --> [*]
```

- **LOOP-002** `rubicon loop` MUST iterate with failure feedback, detect stuck loops and iteration limits, and abort on mid-run contract tampering.
  - Verify: `run "cargo test --quiet --test cli -- worker_loop_iterates_with_feedback_and_passes worker_loop_detects_stuck_and_max_iterations worker_loop_aborts_on_contract_lock_or_spec_tampering" timeout 10m`
- **LOCK-001** `rubicon lock` MUST generate deterministic SHA-256 locks for specs, globs, and Lean 4 theorem statements.
  - Verify: `run "cargo test --quiet --test cli contract_lock_is_deterministic_and_verifies_files_and_theorems" timeout 10m`
- **PIN-001** `--pin` MUST reject untracked or uncommitted specs.
  - Verify: `run "cargo test --quiet --test cli git_pin_rejects_uncommitted_and_untracked_specs" timeout 10m`
- **PROM-001** `rubicon promote` MUST strip worker front matter keys while preserving the Markdown specification.
  - Verify: `run "cargo test --quiet --test cli promote_strips_worker_keys_and_archives_original" timeout 10m`
- **SCHED-001** Schedules (`always`, `heavy`, `manual`), explicit `Skip:`, `Property:`, `Review:`, and `Human:` criteria MUST execute according to context.
  - Verify: `run "cargo test --quiet --test cli schedules_explicit_skips_property_review_and_human_criteria" timeout 10m`
- **IGN-001** `.rubiconignore` MUST filter recursive spec discovery with fnmatch globs and `!` negation.
  - Verify: `run "cargo test --quiet --test cli rubiconignore_excludes_and_negates_specs_during_discovery" timeout 10m`

## Examples

- **EX-001** The committed Gates of the examples MUST match their specs.
  - Verify: `run "cargo run --quiet -- build examples/checkout/spec.md --check" timeout 5m`
  - Verify: `run "cargo run --quiet -- build examples/checkout-en/spec.md --check" timeout 5m`
  - Verify: `run "cargo run --quiet -- build examples/contract-bdd/spec.md --check" timeout 5m`
  - Verify: `run "cargo run --quiet -- build examples/worker-loop/spec.md --check" timeout 5m`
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
