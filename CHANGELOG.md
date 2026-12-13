# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/). The IR schema `rubicon.spec/v1` and
the rule codes are part of the public interface.

## [0.1.0] - Unreleased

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
