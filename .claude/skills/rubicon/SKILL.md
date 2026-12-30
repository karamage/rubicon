---
name: rubicon
description: Check, structure and gate Markdown specifications with the rubicon CLI. Use when writing or editing a spec, requirements or design document in Markdown (spec.md, SPEC.md, specs/, docs/specs/), when a requirement id like PAY-001 appears, when asked whether a spec is complete or consistent, and before reporting implementation work done in a repository that has a rubicon gate. Also use for decision tables, state transition tables and acceptance criteria written in Markdown.
---

# rubicon

rubicon checks the logic of a Markdown spec, proves its decision tables and state machines with meta-lang, and runs the generated Quality Gate against the code. Its output is deterministic. Trust it over your own reading of the spec.

## When you edit a spec

1. Run `rubicon check <spec> --format agent` after every edit.
2. Fix findings in the Markdown in the order given. Errors first. A counterexample (`uncovered input: (plan: Team, months: 0)`) names the case to add, so add a row for it and do not delete the column.
3. Do not silence findings with `<!-- rubicon-disable -->` unless the user asks. A vague word (`RB0301`) needs a number, not a suppression. If you do not know the number, ask the user.
4. Keep formalization coverage from going down. Give each new MUST a `Verify:` check, a decision table, a state machine or a `Trace:` glob. A table only proves a requirement that points at it (`MUST follow this table`).
   `RB0605` and `RB0508` mean that a sentence contradicts a state machine or table. Ask the user which one is right.
5. Run `rubicon build <spec>` and include the regenerated `.meta` in the same change. CI runs `rubicon build --check`.

How to write each construct: `docs/writing-specs.md` in the rubicon repository, or `rubicon init` for a starter file. `rubicon explain <CODE>` explains any finding.

## When you implement against a spec

1. Read the spec, not only the task. Requirement ids are the contract.
2. Before you report the work done, run `rubicon gate <spec> --format agent`.
3. If the gate fails, fix the implementation. Never edit the spec, the generated `.meta`, `meta.lock` or protected test files to make the gate pass. Those files are the judge. A `RULER` failure means a protected file changed: revert that change.
4. If you believe the spec itself is wrong, stop and tell the user which requirement and why. Do not change it yourself.

## Commands

| Command | Use |
|---|---|
| `rubicon check [paths] --format agent` | findings as a numbered fix list (accepts `.md`, `.feature.md`, `.feature`; supports `--pin` and `--format jsonl`) |
| `rubicon check --strict --min-coverage 80` | also fail on warnings or low coverage |
| `rubicon compat <spec> --base main --format agent` | check backward compatibility against a git ref or older spec |
| `rubicon build <spec> [--check]` | write (or verify) the gate |
| `rubicon gate <spec> --format agent` | run the gate + typed criteria against the code (supports `--pin`, `--lock`, `--auto\|--extended\|--full`, `--format jsonl`) |
| `rubicon loop <spec> --worker "<cmd>"` | run a formally verified worker loop with failure feedback, stuck detection, and in-memory contract lock checks |
| `rubicon lock [paths] [--check]` | generate or verify `rubicon.lock` (SHA-256 of specs, gates, locked tests, and Lean 4 theorem statements) |
| `rubicon promote <spec> [-o out] [--archive]` | strip temporary worker front matter keys to freeze a permanent CI gate spec |
| `rubicon emit <spec> --to ir\|meta\|gherkin\|pickles\|vectors\|trace` | structured views, compiled Pickles, or BVA/negative test vectors |
| `rubicon emit <spec> --to gherkin --synthesize` | materialize decision tables and state machines as Gherkin Scenario Outlines |
| `rubicon mutate <spec> --format agent` | change boundaries, outputs and transitions one at a time and list those no check notices |
| `rubicon explain [CODE]` | what a rule means and how to fix it |

Exit codes: 0 clean/passed, 1 findings/breaking/gate/loop failure, 2 usage, spec, or integrity/contract lock violation.
