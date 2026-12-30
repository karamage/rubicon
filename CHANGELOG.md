# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/). The IR schema `rubicon.spec/v1` and
the rule codes are part of the public interface.

## [0.3.0] - 2026-12-30

### Added

- **Requirements are decided against the models in the same spec.** `A Cancelled order MUST NOT become Shipped` (`取消の注文は出荷済みになってはならない`) is proved or refuted against the state machine with the shortest path (`RB0605`), and `The fee MUST be at most 40` against the rows of the decision table (`RB0508`). Conditional sentences and exceptions are left undecided. The IR gains `claims`.
- **Undefined events** (`RB0608`, note): state and event combinations with no transition are listed until `Otherwise: reject` or `Otherwise: ignore` (`それ以外: 拒否` / `無視`) closes them. The IR gains `machines[].otherwise`, and negative test vectors expect the declared behavior.
- **Mutation testing (`rubicon mutate`)**: moves boundaries, changes outputs and deletes transitions, and lists the changes that no `Bind:` vector, example, requirement or proof notices. `Bind:` commands run once per invocation, not once per change.
- `Bind:` on a requirement with a state machine tests the machine against the implementation. It was silently ignored before.
- **Browser playground** on the [documentation site](https://karamage.github.io/rubicon/): the analyzer compiled to WebAssembly checks a spec in the page, in English and Japanese, without sending it anywhere.
- The catalogue now has **63 rules**.

### Changed

- **A requirement is `proved` only when its own sentences are.** Any requirement with a table or state machine attached used to count, whatever its text said. A sentence that neither points at the model (`MUST follow this table`) nor was decided against it now counts as unverified, so formalization coverage can drop for specs that relied on this. `RB0209` names the affected requirements.
- A table below a list of requirements belongs to the requirement that points at it, not always to the last one.

### Fixed

- `between 0 and 50` without a unit was not recognized as a numeric constraint.

## [0.2.0] - 2026-12-17

### Added

- **Formally verified Worker Loop Orchestrator (`rubicon loop`)** inspired by `tskovlund/qed`:
  - Pure-core deterministic state machine (`src/state_machine.rs`) — formally modeled and proved deadlock-free & 100% reachable in rubicon's own `SPEC.md` — with absorbing terminal states, guaranteed termination (`max_iterations`), stuck detection (`stuck_threshold`), and no skipped verification.
  - Works with any coding agent CLI or script (`--worker`, `--prompt`, or front matter `worker:`/`worker_prompt:`), passing structured failure feedback via `RUBICON_WORKER_PROMPT`, `RUBICON_WORKER_ITERATION`, and `RUBICON_WORKER_FAILURES_FILE`.
  - 3-point SHA-256 spec integrity verification (before worker spawn, before verification, after verification) plus in-memory contract lock verification that aborts immediately with exit code 2 on tampering.
- **Deterministic SHA-256 Contract Lock (`rubicon lock`)**:
  - Generates and verifies `rubicon.lock` (`rubicon.lock/v1`) locking spec files, generated `.meta` gates, pure-Rust `**` expanded `protect:`/`Lock:` globs, formal contract fingerprints, and Lean 4 theorem statements (extracting signatures up to top-level `:=` so proof bodies can be completed while theorem weakening is caught).
  - Loaded once into memory during `rubicon loop` to prevent TOCTOU races and on-disk lock tampering.
- **Git Pinning (`--pin`)**:
  - Added `--pin` to `check`, `gate`, and `loop` to require specs to be tracked by git and match `HEAD` cleanly.
- **Full Verification Spectrum, Schedules & Explicit Skips**:
  - New bilingual Markdown clauses: `Schedule:` (`always`, `heavy`, `manual`), `Skip:` (explicit documented skip, never silent), `Lock:`, `Property:`, `Proof:` (`lean4 Module.theorem` with `lake build` and transitive `uses 'sorry'` detection), `Review:` (external reviewer CLI with structured JSON verdict parsing), and `Human:` (interactive `[y/n]` sign-off that rejects non-interactive contexts).
  - Schedule filtering flags `--auto` (auto-enabled when `CI=true`), `--extended`, and `--full` across `gate` and `loop`.
  - 3 new lint rules (`RB0214` invalid schedule, `RB0215` invalid proof target, `RB0216` unsafe lock glob), bringing the catalogue to **60 rules**.
- **Promote Workflow (`rubicon promote`)**:
  - Strips temporary worker-loop front matter keys while preserving the Markdown specification verbatim (`--output`, `--in-place`, `--archive`).
- **Streaming JSON Lines (`--format jsonl`) & `.rubiconignore`**:
  - Real-time NDJSON event streaming across `check`, `gate`, `loop`, and `lock`.
  - `.rubiconignore` support with O(p×n) fnmatch globs (`*`, `?`, `[abc]`, `[!abc]`, `[a-z]`) and `!` negation (last match wins) in recursive spec discovery.
- Added `examples/worker-loop/` demonstrating the full `loop` → `lock` → `promote` → `gate` lifecycle.

## [0.1.1] - 2026-12-13

### Added

- Full **Gherkin & Markdown-with-Gherkin (MDG)** support inspired by `cucumber/gherkin`:
  - `Rule:`, `Background:`, `Scenario Outline:`, `Examples:`, step `DataTable`, step `DocString`, and `@tags` / MDG backtick tags inside `.md`, `.feature.md`, `.feature`, and ```` ```gherkin ```` blocks.
  - 11 Gherkin dialects via `# language:` (`en`, `ja`, `fr`, `de`, `es`, `pt`, `zh-CN`, `zh-TW`, `ko`, `it`, `ru`).
  - Deterministic Cucumber **Pickle compiler** (`rubicon emit --to pickles`, schema `rubicon.pickles/v1`) and `@cucumber/tag-expressions` filter (`--tags "@smoke and not @wip"`).
  - 6 new rules (`RB0803`–`RB0808`): missing `Examples`, placeholder mismatch, duplicate scenarios/malformed tags, **examples contradicting decision tables or state machines**, out-of-domain example values (with `@negative` support), and Gherkin syntax errors.
- **Generative BVA & negative test vector synthesis** inspired by `specmatic`:
  - `rubicon emit --to vectors` (`rubicon.vectors/v1`, with `--only-positive`) generates boundary-value and out-of-domain vectors for decision tables, 100% transition coverage + disallowed-transition vectors for state machines, and boundary tuples for numeric constraints.
  - `rubicon emit --to gherkin --synthesize` materializes proved decision tables and state machines into runnable Gherkin `Scenario Outline` + `Examples` tables.
- **Spec backward compatibility checking (`rubicon compat`)** inspired by `specmatic backward-compatibility-check`:
  - Compare two spec files (`rubicon compat old.md new.md`) or compare against a local git ref (`rubicon compat spec.md --base main`).
  - Contravariant-input / covariant-output type checks (`BC0101`–`BC0106`), exhaustive decision-table behavioral diff with counterexamples (`BC0201`–`BC0204`), state-machine transition compatibility (`BC0301`–`BC0306`), constraint tightening (`BC0401`–`BC0403`), and requirement strength/polarity changes (`BC0501`–`BC0505`).
  - Output formats: `human`, `agent`, `json` (`rubicon.compat/v1`), `github`, and `markdown`.

## [0.1.0] - 2026-12-13

### Added

- `rubicon check`: 51 rules over structure, requirements, language, terms,
  decision tables, state machines, numeric constraints, scenarios and
  formalization, in English and Japanese. Output formats: human, agent, json,
  github and sarif.
- Decision tables and state machines written as Markdown tables or Mermaid
  `stateDiagram` are proved by meta-lang: complete, consistent, no dead rows,
  reachable, deadlock-free. Counterexamples use the author's own labels.
- `rubicon emit`: the JSON IR `rubicon.spec/v1` (with a JSON Schema), the
  meta-lang Quality Gate, Gherkin features and a traceability matrix.
- `rubicon build [--check]` and `rubicon gate`: generate the gate, detect drift,
  and run it against the codebase with the embedded meta-lang engine.
- `Bind:` clauses test a requirement's decision table against the
  implementation.
- Formalization coverage, with `coverage:` / `--min-coverage` as a gate.
- Suppression comments, front matter `disable:`, `rubicon explain`,
  `rubicon init`, a GitHub Action and a Claude Code skill.
- rubicon is specified by its own `SPEC.md`, and CI runs `rubicon gate SPEC.md`.
