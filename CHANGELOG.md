# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/). The IR schema `rubicon.spec/v1` and
the rule codes are part of the public interface.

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
