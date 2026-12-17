<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/hero-light.svg">
    <img alt="rubicon — Markdown specification linter, formal verifier for decision tables and state machines, Gherkin/MDG validator, and deterministic meta-lang Quality Gate" src="docs/assets/hero-light.svg" width="100%">
  </picture>
</p>

<p align="center">
  <b>Cross from prose to proof.</b> Deterministic Markdown specification linter, formal verifier, and Quality Gate compiler for Spec-Driven Development &amp; AI coding agents.
</p>

<p align="center">
  <a href="https://github.com/karamage/rubicon/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/karamage/rubicon/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/karamage/rubicon/releases"><img alt="Release" src="https://img.shields.io/github/v/release/karamage/rubicon?color=9e2a2b"></a>
  <img alt="Rust 1.88+" src="https://img.shields.io/badge/rust-1.88%2B-orange">
  <img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%2FApache--2.0-blue">
  <a href="https://karamage.github.io/rubicon/"><img alt="Docs &amp; Guide" src="https://img.shields.io/badge/docs-GitHub%20Pages-2f7a3e"></a>
  <a href="README.ja.md"><img alt="日本語 README" src="https://img.shields.io/badge/README-日本語-red"></a>
</p>

<p align="center">
  <a href="https://karamage.github.io/rubicon/">Docs &amp; Guide</a> ·
  <a href="https://karamage.github.io/rubicon/rules.html">57 Rules</a> ·
  <a href="#60-seconds">Quick Start</a> ·
  <a href="#what-you-write">Spec Syntax</a> ·
  <a href="#executable-gherkin-example-validation--test-synthesis">Gherkin / MDG &amp; BVA</a> ·
  <a href="#backward-compatibility-rubicon-compat">Compat Check</a> ·
  <a href="#how-rubicon-compares">Comparison</a> ·
  <a href="#with-coding-agents">AI Agents</a> ·
  <a href="#in-an-editor-prose-studio">Editor</a> ·
  <a href="docs/ir-schema.json">IR Schema</a>
</p>

# rubicon

**Cross from prose to proof.** `rubicon` is a fast, deterministic **Markdown specification linter** and **formal verification** CLI built in Rust for **Spec-Driven Development (SDD)** and AI-assisted engineering. It reads the plain Markdown specs you already write (in English or Japanese), checks 57 structural, linguistic, and logical rules, formally proves your **decision tables** and **state machines** (including Mermaid `stateDiagram`), validates **Gherkin / MDG** examples, checks **backward compatibility** across git refs, lifts specs into a deterministic JSON IR, and compiles them into a tamper-proof [meta-lang](https://github.com/karamage/meta-lang) **Quality Gate** that blocks non-conforming code in CI and coding-agent loops (Claude Code, Cursor, Codex, Gemini CLI).

[Documentation Site](https://karamage.github.io/rubicon/) · [日本語版 README](README.ja.md) · [Rule Catalogue (57 rules)](docs/rules.md) · [Writing Specs Guide](docs/writing-specs.md) · [IR JSON Schema](docs/ir-schema.json)

![rubicon finding a missing case, an overlapping row, a numeric contradiction and a dead-end state in a plain Markdown spec](docs/demo.svg)

The spec above is ordinary Markdown: bullets with ids, a table, a transition table. Nobody wrote a test, and no LLM ran. rubicon found:

- a plan the discount table forgot (`Team`);
- two rows that disagree at `months = 12`;
- a password rule that no password can satisfy;
- a subscription that can get stuck in `Suspended` forever, with the path that leads there.

## Why

AI-assisted development chains non-deterministic steps. The model reads a Markdown spec, designs, implements, and then a model reviews. If each step is right 90% of the time, five steps are right 59% of the time. The fix is not a better prompt. It is to cut the chain and put a **deterministic gate** at the exit ([background, in Japanese](https://zenn.dev/karamage/articles/b43b54961559ea)).

The first link in that chain is the spec itself. When the spec is vague, contradictory or incomplete, every later step inherits the problem, and no review catches what the spec never decided. rubicon makes that first link checkable:

| | Prose spec | rubicon |
|---|---|---|
| "Retry appropriately" | each reader picks a number | `RB0301` vague term: give a bound |
| A table that misses a case | the implementer decides | `RB0501` proved incomplete, with the missing input |
| Two rules that contradict | found in production | `RB0210` / `RB0701` before merge |
| BDD examples drift from the spec | silent divergence | `RB0806` / `RB0807` checks `Examples:` against tables & machines |
| Did this PR break compatibility? | guessed in review | `rubicon compat --base main` evaluates old inputs against the new spec |
| "MUST NOT use floats" | a review comment, sometimes | a gate check that fails the build, with your own hint |
| Is the spec done? | a feeling | **formalization coverage**: 14% → 100% |

## Install

```sh
cargo install --git https://github.com/karamage/rubicon
```

This needs Rust 1.88 or later. The binary embeds meta-lang, so there is nothing else to install.

Prebuilt binaries for Linux (x86_64, aarch64), macOS (Intel, Apple silicon) and Windows (x86_64) are attached to each [release](https://github.com/karamage/rubicon/releases), with SHA-256 checksums.

## 60 seconds

```sh
rubicon init --lang en        # writes spec.md that uses every construct
rubicon check spec.md         # logic, language, proofs, coverage
rubicon build spec.md         # writes spec.meta, the Quality Gate
rubicon gate spec.md          # runs the gate against your code
```

![A clean spec: both models proved, 100% formalization](docs/demo-pass.svg)

`rubicon check` with no arguments looks for `spec.md`, `SPEC.md`, `specs/` and `docs/specs/`.

## CLI commands at a glance

| Command | Purpose | Key flags |
|---|---|---|
| `rubicon init` | Generate a complete starter `spec.md` (`ja` or `en`) | `--lang en\|ja`, `--force` |
| `rubicon check [paths...]` | Lint Markdown & `.feature` specs, prove decision tables & state machines, report coverage | `--strict`, `--format human\|agent\|json\|github\|sarif`, `--min-coverage <N>` |
| `rubicon build <spec>` | Compile the spec into a deterministic `.meta` Quality Gate | `--check` (CI drift check), `-o <path>` |
| `rubicon gate <spec>` | Check the spec, compile the gate, and verify the codebase against it | `--format`, `--base <ref>`, `--static-only`, `--strict` |
| `rubicon emit <spec>` | Render structured views ("scenes") from the spec | `--to ir\|meta\|gherkin\|pickles\|vectors\|trace`, `--tags`, `--synthesize` |
| `rubicon compat <old> <new>` | Detect breaking contract changes between spec versions or git refs | `--base <git-ref>`, `--format human\|agent\|json\|github\|markdown`, `--strict` |
| `rubicon explain [CODE]` | Show documentation, bad/good examples, and fixes for any rule | `--lang en\|ja`, `--markdown` |

## What you write

Write plain Markdown. rubicon recognizes conventions that most spec writers already use, in English and Japanese:

````markdown
---
spec: checkout
tier: standard
coverage: 80          # fail below 80% formalization
---

## Glossary
| Term | Definition |
|---|---|
| Merchant | A business that sells through checkout |

## Types
- Plan: Free | Pro | Team
- amount: 0..=1000000

## Money
- **PAY-001** Amounts MUST be integer yen; floating point MUST NOT be used.
  - Rationale: rounding errors overcharged customers (incident #142)
  - Verify: `files "src/payments/**/*.ts" must not contain /parseFloat|toFixed/`
  - Hint: keep integer yen and format only for display

## Fees
- **FEE-001** The Merchant fee MUST follow this decision table.

Decision table: fee

| plan | amount  | → | fee |
|------|---------|---|-----|
| Free | 0..=999 | → | 0   |
| Free | >= 1000 | → | 50  |
| Pro  | -       | → | 0   |
| Team | -       | → | 0   |

## Order lifecycle
- **ORD-001** An Order MUST move only along these transitions.

```mermaid
stateDiagram-v2
    [*] --> Draft
    Draft --> AwaitingPayment : submit
    AwaitingPayment --> Paid : pay
    AwaitingPayment --> Cancelled : cancel
    Paid --> Shipped : ship
    Shipped --> [*]
    Cancelled --> [*]
```
````

| Construct | Recognized as | Proved / checked by |
|---|---|---|
| `- **PAY-001** … MUST …` (also headings, `[PAY-001]`, `` `PAY-001` ``) | requirement with strength (MUST, MUST NOT, SHOULD, MAY; しなければならない, してはならない, …) | structure and language rules |
| `Verify:` / `検証:` + `` `meta-lang` `` | a gate check | meta-lang at `rubicon gate` |
| `Trace:` / `テスト:` + `` `tests/**` `` | a link from the requirement to its tests | meta-lang (test files must mention the id) |
| A table with a `→` column, or a caption `Decision table:` / `判定表:` | decision table | **proved** complete, consistent, no dead rows |
| A `From / Event / To` table (`現在の状態 / イベント / 次の状態`) or Mermaid `stateDiagram` | state machine | **proved** reachable, deadlock-free, deterministic |
| "at most 8 characters", "500ms以内" | numeric constraint | contradictions found across the whole document |
| `Given / When / Then` (`前提 / もし / ならば`), MDG (`Rule`, `Background`, `Scenario Outline`, `Examples`), ```` ```gherkin ````, `.feature` | BDD scenarios & pickles | completeness, placeholder match, **validated against tables/machines**, tag-filtered `.feature` & Pickles JSON |
| `Bind:` + `` `cli "…"` `` | the command that implements a decision table | every test vector run against your code |
| ```` ```meta ```` blocks | raw meta-lang (laws, `run`, `json`, …) | meta-lang |

See [docs/writing-specs.md](docs/writing-specs.md) or the [online guide](https://karamage.github.io/rubicon/guide.html) for the full list.

## What it checks

57 rules in nine families, each with a stable code, an explanation (`rubicon explain RB0501`) and a fix ([searchable online catalogue](https://karamage.github.io/rubicon/rules.html)):

| Family | Examples |
|---|---|
| Structure `RB01` | skipped heading levels, broken `#anchor` links, front matter typos |
| Requirements `RB02` | duplicate ids, references to ids that do not exist, compound requirements, MUSTs that no check backs, **contradictory requirements** |
| Language `RB03` | vague (`appropriately`, `適切に`), escape clauses (`where possible`, `原則として`), open lists (`etc.`, `など`), `TBD`, ambiguous `it` / `それ`, subjective, speculative, double negatives |
| Terms `RB04` | terms defined twice, defined terms never used, **表記ゆれ** (`ユーザー` / `ユーザ`) |
| Decision tables `RB05` | **incomplete**, **overlapping**, dead rows, invalid cells, mixed column types |
| State machines `RB06` | **unreachable states**, **dead ends**, nondeterministic transitions, undeclared initial state |
| Constraints `RB07` | **contradictory numeric bounds**, incompatible units for the same subject |
| Scenarios `RB08` | missing `Then`/`When`, `Scenario Outline` without `Examples`, placeholder mismatch, duplicate scenario, **example contradicts decision table or state machine**, out-of-domain example, Gherkin syntax errors |
| Formal `RB09`–`RB10` | embedded meta-lang errors, coverage below the minimum, generated gate out of date |

Everything is deterministic. The same input gives byte-identical output on every machine, with no LLM, no network and no timestamps. The checks are fast enough for a pre-commit hook: a typical spec takes milliseconds.

## Structured primary data

The spec is the source of truth, and rubicon renders it into the views each audience needs ("scenes"):

```sh
rubicon emit spec.md --to ir        # JSON IR (rubicon.spec/v1): requirements, terms, types, tables, machines, constraints, scenarios, verdicts
rubicon emit spec.md --to meta      # the meta-lang Quality Gate
rubicon emit spec.md --to gherkin   # .feature files (supports --tags "@smoke and not @wip" and --synthesize)
rubicon emit spec.md --to pickles   # compiled executable Cucumber Pickles JSON (rubicon.pickles/v1)
rubicon emit spec.md --to vectors   # generative positive, boundary (BVA), and negative test vectors (rubicon.vectors/v1)
rubicon emit spec.md --to trace     # requirement → check → test traceability matrix
```

The IR is documented by a JSON Schema ([docs/ir-schema.json](docs/ir-schema.json)) and is stable within `v1`. Use it to drive test generation, dashboards, or your own checks.

## Executable Gherkin, example validation & test synthesis

Write **Markdown with Gherkin (MDG)** (`Rule:`, `Background:`, `Scenario Outline:`, `Examples:`, `DataTable`, `DocString`, `` `@tags` ``) directly inside `.md` or `.feature.md`, or pass `.feature` files straight to `rubicon check` (11 Gherkin dialects via `# language:`).

When an `Examples:` table matches a decision table, state machine or declared type in the same spec, rubicon validates every row against the formal model:

```
error[RB0806]: example contradicts decision table `fee` (plan=Free, amount=1000): table produces `50`, example expects `0`
  --> spec.md:30
   |
30 | | Free | 1000 | 0 |
   |
17 | | Free | >= 1000 | → | 50 |
   | - matching decision table row
```

Tag intentional out-of-bounds cases `@negative` — rubicon verifies they violate the contract instead of flagging them. Or let rubicon **synthesize** positive, boundary (BVA), and negative vectors straight from your proved tables and state machines:

```sh
rubicon emit spec.md --to vectors                # JSON vectors (decision BVA + negative, 100% transition coverage + disallowed events)
rubicon emit spec.md --to gherkin --synthesize   # runnable Scenario Outlines + Examples tagged @generated @positive @boundary @negative
```

## Backward compatibility (`rubicon compat`)

Before merging a spec change, check whether it breaks existing consumers or implementations — offline, straight against git history:

```sh
rubicon compat spec.md --base main                  # also: rubicon compat v1.md v2.md
rubicon compat spec.md --base main --format markdown
```

```
breaking[BC0103]: enum variant removed from `Plan` (`Team`) (L24 → L24)
breaking[BC0203]: previously handled input is no longer covered in `fee` (plan=Team, amount=0) (L45 → L40)
breaking[BC0203]: decision table behavior changed: `fee` (plan=Free, amount=1000): `50` → `100` (L43 → L43)
breaking[BC0304]: transition removed from `Order lifecycle` (`AwaitingPayment` --`cancel`--> `Cancelled`) (L56 → L50)
breaking[BC0401]: numeric constraint tightened: `checkout API` (<= 500 ms → <= 200 ms) (L64 → L62)

✗ BREAKING CHANGES (5 breaking) · 0 warnings · 0 compatible additions
```

Additive changes (adding an input enum variant, widening an input range, adding a new transition or requirement) pass as compatible. Outputs are covariant, inputs are contravariant, and every old decision-table partition is evaluated against the new table.

## Formalization coverage

Not every sentence needs to be formal on day one. rubicon measures how much of the spec a machine can enforce:

- **proved**: a decision table or state machine verified by meta-lang;
- **checked**: a `Verify:` snippet that runs in the gate;
- **traced**: linked to tests that must mention the id;
- **none**: prose only.

`coverage = gated normative statements / all normative statements`. Set `coverage: 80` in the front matter, or pass `--min-coverage 80`, to stop the spec from regressing into prose.

## Proof, then conformance

A proof shows that the table is right. `Bind:` shows that the code agrees with it. meta-lang derives a test vector for every partition of the table's inputs, and the gate runs your command for each one:

```markdown
- **EXIT-001** `rubicon check` MUST exit with the code in this table.
  - Bind: `cli "sh scripts/exit-code.sh {errors} {warnings} {strict}"`
```

```
✗ decision exit conformance via cli "sh scripts/exit-code.sh {errors} {warnings} {strict}" (8 vectors)
  `exit` row 3: (errors: false, warnings: true, strict: false) expected `1`, got `0`
```

rubicon is held to its own [SPEC.md](SPEC.md) this way. CI runs `rubicon gate SPEC.md` and nothing else. That gate proves the exit-code table and binds it to the real binary. It also runs rustfmt, clippy and the tests, and checks that every rule has a fixture that triggers it.

## How rubicon compares

| Capability | rubicon | Markdown + LLM review | Vale / markdownlint | Cucumber / Gherkin | TLA+ / Alloy |
|---|---|---|---|---|---|
| Author in plain Markdown (EN & JA) | Yes | Yes | Yes | Partial (`.feature`) | No (dedicated DSL) |
| Deterministic, offline, millisecond CI | Yes | No (probabilistic) | Yes | Yes | Yes |
| Ambiguity, RFC 2119 & terminology linting | Yes (57 rules) | Unreliable | Style only | No | No |
| Formal proofs (completeness, deadlocks) | Yes (meta-lang) | No | No | No | Yes |
| Cross-validate BDD examples vs. models | Yes (`RB0806`/`RB0807`) | No | No | Runtime only | No |
| Spec backward-compatibility diff (`compat`) | Yes (offline git diff) | No | No | No | No |
| Tamper-proof Quality Gate for coding agents | Yes (`RULER` + `--format agent`) | No | No | No | No |

## In CI

```yaml
# .github/workflows/spec.yml
on: [push, pull_request]
jobs:
  spec:
    runs-on: ubuntu-latest
    permissions: { contents: read, security-events: write }
    steps:
      - uses: actions/checkout@v4
        with: { fetch-depth: 0 }
      - uses: karamage/rubicon@v0.1.1
        with:
          args: check specs/ --format github --strict
      - uses: karamage/rubicon@v0.1.1
        with:
          args: build specs/checkout.md --check   # the committed gate must match the spec
      - uses: karamage/rubicon@v0.1.1
        if: github.event_name == 'pull_request'
        with:
          args: compat specs/checkout.md --base origin/${{ github.base_ref }} --format github
```

`--format sarif` feeds GitHub code scanning, and `--format json` feeds anything else.

## With coding agents

Works with **Claude Code**, **Cursor**, **Codex**, and **Gemini CLI**. The article's three principles map directly onto rubicon:

1. **Scale the gate to the damage.** `tier: prototype | standard | critical` in the front matter. `critical` requires every requirement to be traced to a test.
2. **The implementer never touches the judge.** The generated gate protects the Markdown spec and itself. If an agent edits either one, `rubicon gate` fails with `RULER`.
3. **Reject with deterministic, actionable errors.** `--format agent` prints numbered fixes with file, line and the hint from your spec, and tells the agent to fix the code, not the gate.

A [Claude Code skill](.claude/skills/rubicon/SKILL.md) is included. Copy it into your project so the agent runs `rubicon check` after it edits a spec and `rubicon gate` before it reports done.

## In an editor: Prose Studio

If you would rather see findings while you type, use **Prose Studio** in [CC Harness Studio](https://github.com/karamage/cc-harness-studio), a free macOS app. It runs the same rubicon engine in-process on every keystroke, offline and without an LLM, and shows each finding on its line.

<p align="center">
  <a href="https://github.com/karamage/cc-harness-studio#8-prose-studio--a-logic-checker-for-the-markdown-specs-you-already-write">
    <img src="site/assets/prose-studio.webp" alt="Prose Studio in CC Harness Studio: a Japanese Markdown spec whose discount table misses the input (Team, -) and has two rows that disagree on (Pro, 12), with an Add rows button and an evaluator" width="880">
  </a>
  <br>
  <sub>The discount table from the demo above, written in Japanese. Add rows inserts the missing case as <code>TBD</code>, and rubicon keeps reporting it until someone decides.</sub>
</p>

- **Findings and quick fixes in the editor**: each finding shows its rule code and reason, and safe fixes (insert the policy line, unify a term, uppercase a modal, silence one line) take one click.
- **Tables and machines you can inspect**: an evaluator answers "what does the table say for `(Pro, 12)`?", and state machines are drawn with unreachable states and dead ends marked, plus a step-through simulator.
- **From the draft to the gate**: a coverage ring, traceability matrix and logic graph show which MUSTs are unchecked. You can compare the buffer with `HEAD` or any revision, compile the gate, or generate a Claude Code `Stop` hook and a GitHub Actions workflow.

[Download CC Harness Studio](https://github.com/karamage/cc-harness-studio/releases/latest) (macOS 13+, Apple silicon or Intel; Prose Studio is included from v0.3.0) · [Read about Prose Studio](https://github.com/karamage/cc-harness-studio#8-prose-studio--a-logic-checker-for-the-markdown-specs-you-already-write)

## Suppressing findings

```markdown
<!-- rubicon-disable-next-line RB0301 -->
- **UX-004** The page MUST load quickly.   ← kept vague on purpose, for now

<!-- rubicon-disable RB0402 -->
… <!-- rubicon-enable -->
```

Or set `disable: [RB0402]` in the front matter for the whole file.

## How it works

```
Markdown ──► blocks ──► IR (rubicon.spec/v1) ──► meta-lang ──► proof ──► findings mapped back to Markdown lines
               │            │                                      │
               └─ lint ─────┴─ structure · language · terms ───────┴─► human / agent / json / github / sarif
```

rubicon parses with [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark), recognizes the conventions above with dictionaries and regular expressions, and generates meta-lang with a line map. It then compiles in-process, and maps every meta-lang diagnostic back to the Markdown line and to your own labels. Japanese state names stay Japanese in counterexamples.

## Limits

- Recognition uses conventions, not understanding. A requirement written as a paragraph with no keyword and no id is invisible, though `RB0204` finds normative sentences that have no id.
- Contradiction detection compares statements of the same shape. Two statements with the same predicate and opposite polarity are found. A contradiction that needs world knowledge is not.
- Decision tables over integers are proved over the declared domain. When you declare none, rubicon assumes `≥ 0` if no row is negative, and says so (`RB0507`).

## Related projects

- [meta-lang](https://github.com/karamage/meta-lang) — the formal specification language and Quality Gate engine embedded inside rubicon.
- [CC Harness Studio](https://github.com/karamage/cc-harness-studio) — a macOS studio for coding-agent harnesses. Its Prose Studio view embeds rubicon as a live spec editor.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). In short: `cargo build && ./target/debug/rubicon gate SPEC.md`.

## License

MIT or Apache-2.0, at your option.
