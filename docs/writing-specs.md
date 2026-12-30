# Writing specs rubicon understands

rubicon reads plain Markdown. You do not learn a new language. You follow a few conventions that most spec writers already use, and each one you adopt makes more of the spec checkable. Everything below works in English and in Japanese, and the two may be mixed in one file.

Run `rubicon init --lang en` (or `--lang ja`) for a starter file that uses every construct.

- [Front matter](#front-matter)
- [Requirements](#requirements)
- [Clauses under a requirement](#clauses-under-a-requirement)
- [Glossary](#glossary)
- [Types](#types)
- [Decision tables](#decision-tables)
- [State machines](#state-machines)
- [Numeric constraints](#numeric-constraints)
- [Scenarios and Markdown with Gherkin (MDG)](#scenarios-and-markdown-with-gherkin-mdg)
- [Generative test vectors](#generative-test-vectors)
- [Which requirements count as proved](#which-requirements-count-as-proved)
- [Mutation testing (`rubicon mutate`)](#mutation-testing-rubicon-mutate)
- [Backward compatibility (`rubicon compat`)](#backward-compatibility-rubicon-compat)
- [Worker loop, contract locks, and verification spectrum](#worker-loop-contract-locks-and-verification-spectrum)
- [`.rubiconignore`](#rubiconignore)
- [Raw meta-lang](#raw-meta-lang)
- [Identifiers and Japanese labels](#identifiers-and-japanese-labels)
- [Suppressing findings](#suppressing-findings)

## Front matter

All keys are optional.

```yaml
---
spec: checkout          # meta-lang spec name (default: from the file name)
title: Checkout         # default: the first H1
tier: standard          # prototype | standard | critical
lang: en                # message language (default: detected from the text)
version: 1.4.0
coverage: 80            # minimum formalization coverage, in percent
protect: [tests/acceptance/**]   # extra files the implementer may not touch
trace: [tests/**]       # default test globs for every requirement
gate: gates/checkout.meta        # where `rubicon build` writes (default: <spec>.meta)
disable: [RB0402]       # rules silenced for this file
# Optional worker loop & review configuration (stripped by `rubicon promote`):
worker: claude -p "$RUBICON_WORKER_PROMPT"   # worker shell command for `rubicon loop`
worker_prompt: Implement the checkout logic  # managed prompt with automatic failure feedback
worker_workdir: .                            # working directory for worker (default ".")
worker_timeout: 3600                         # worker timeout in seconds (or `30m`, `1h`)
max_iterations: 10                           # iteration cap (default 10)
stuck_threshold: 3                           # consecutive identical failures before stuck (default 3)
review_command: my-reviewer                  # default external CLI for `Review:` criteria
---
```

Front matter that belongs to other tools (Zenn, Hugo, Docusaurus, …) is ignored. rubicon only reports a key when it looks like a typo of one of its own (`tittle` → `title`).

`tier` scales the gate to the damage a defect would do. In `critical`, meta-lang requires every requirement to be traced to a test.

## Requirements

A requirement is an id followed by a normative statement. Any of these forms works:

```markdown
- **PAY-001** Amounts MUST be integer yen.
- `PAY-002` Refunds MUST go back to the original payment method.
- [PAY-003] Receipts SHOULD be emailed.
- PAY-004: Partial refunds MAY be issued.

### PAY-005 Currency
Prices MUST be shown in JPY.
```

An id is letters, a hyphen, and digits: `PAY-001`, `FR-API-12`, `SEC-7`. Keep one format per prefix, because `RB0207` flags `PAY-1` next to `PAY-001`.

**Strength** comes from the normative keyword:

| Strength | English (RFC 2119) | Japanese |
|---|---|---|
| MUST | MUST, SHALL, REQUIRED | しなければならない, すること, とする, 必須 |
| MUST NOT | MUST NOT, SHALL NOT | してはならない, しないこと, 禁止 |
| SHOULD | SHOULD, RECOMMENDED | すべきである, することが望ましい, 推奨 |
| SHOULD NOT | SHOULD NOT | すべきではない, しないことが望ましい |
| MAY | MAY, OPTIONAL | してもよい, することができる |

Once a document uses uppercase keywords, lowercase `must` is reported (`RB0206`, after RFC 8174). A normative sentence with no id is reported too (`RB0204`). A document that uses no ids at all gets a single summary note instead of one warning per sentence.

## Clauses under a requirement

Write clauses as nested list items (or paragraphs right after the requirement) in the form `Label: value`:

| Clause | Labels | Effect |
|---|---|---|
| Rationale | `Rationale`, `Why`, `Background` · `根拠`, `理由`, `背景`, `目的` | kept in the IR and the gate's `doc` |
| Verify | `Verify`, `Check`, `Gate` · `検証`, `検査`, `チェック` | each `` `code span` `` is a meta-lang check in the gate (**checked**) |
| Hint | `Hint`, `Fix` · `ヒント`, `修正方法`, `対処` | the message shown when the check fails, for humans and agents |
| Trace | `Trace`, `Test`, `Tests` · `テスト`, `トレース` | `` `tests/**` `` globs. A test there must mention the id (**traced**) |
| Depends | `Depends`, `See`, `Related` · `依存`, `関連`, `参照` | references, checked for existence |
| Priority | `Priority`, `MoSCoW` · `優先度`, `重要度` | kept in the IR |
| Bind | `Bind`, `Conformance` · `照合`, `実装照合` | tests the requirement's decision table or state machine against the implementation (see [Decision tables](#decision-tables) and [State machines](#state-machines)) |
| Schedule | `Schedule` · `スケジュール`, `実行条件` | `always`, `heavy`, or `manual` (`RB0214` on invalid values) |
| Skip | `Skip` · `スキップ`, `除外` | explicitly skips verification with a documented reason (shown as `[SKIP]`, never silent) |
| Lock | `Lock`, `Locks` · `ロック`, `固定` | file globs hashed into `rubicon.lock` (`RB0216` on unsafe globs) |
| Property | `Property`, `Property test` · `プロパティ`, `性質テスト` | property-based test command in backticks (optional `timeout 10m`) |
| Proof | `Proof`, `Prover` · `証明`, `形式証明` | external formal proof target (`lean4 Module.theorem`, `RB0215`, auto-locked by theorem statement) |
| Review | `Review`, `Agent review` · `レビュー` | independent external reviewer prompt (optional `` `cmd` `` prefix; defaults to `schedule: heavy`) |
| Human | `Human`, `Manual check` · `目視確認`, `手動確認` | interactive `[y/n]` sign-off instruction (defaults to `schedule: manual`; fails non-interactively) |
| Note | `Note`, `Example` · `備考`, `補足`, `例` | ignored by the checks |
| Acceptance | `Acceptance`, `Scenario` · `受け入れ条件`, `シナリオ` | starts a scenario (see [Scenarios](#scenarios)) |

```markdown
- **PAY-001** Amounts MUST be integer yen; floating point MUST NOT be used.
  - Rationale: rounding errors overcharged customers (incident #142)
  - Verify: `files "src/payments/**/*.ts" must not contain /parseFloat|toFixed/`
  - Hint: keep integer yen and format only for display
  - Trace: `tests/payments/**`
```

Any meta-lang check works in `Verify:`. Examples:

- `` `files "src/**/*.ts" must not contain /console\.log/` ``
- `` `files "src/domain/**" must not import /infra/` ``
- `` `run "npm test -- payments"` ``
- `` `json "report.json" at "/deployments" each d: Deployment { ensure d.approvals >= 2 }` ``

## Glossary

A section titled `Glossary`, `Terms` or `Definitions` (`用語`, `用語集`, `定義`) holds terms. Write them as a two-column table or as `Term: definition` items:

```markdown
## Glossary

| Term | Definition |
|---|---|
| Merchant | A business that sells through checkout |
| Member / Subscriber | A user on a paid plan |
```

`/` separates aliases. A reading in parentheses (`冪等（べきとう）`) is an alias, too. Inline definitions are also picked up anywhere: `「加盟店」とは、…をいう。` and `"Merchant" means …`.

rubicon then reports terms defined twice (`RB0401`) and terms never used (`RB0402`). It also reports spelling variants: `ユーザー` / `ユーザ`, `GitHub` / `Github` (`RB0403`). And it reports words set off in 「」 that are used like terms but never defined (`RB0404`).

## Types

A section titled `Types` (`型`, `データ型`, `ドメイン`) declares the value sets that tables use:

```markdown
## Types

- Plan: Free | Pro | Team
- amount: 0..=1000000
- プラン (Plan): 無料 (Free) | プロ (Pro) | チーム (Team)
```

An enum is a list of values separated by `|` (or `、`, `/`). An integer range is `0..=1000000`, `0〜1,000,000` or `0 to 1000000`.

Declared types make proofs exact. Without one, rubicon infers an enum from the values that appear in the table, and says so (`RB0507`). An inferred enum can never be incomplete, because the table defines it. So declare the type whenever completeness matters.

## Decision tables

A table is a decision table when it has an arrow column (`→`, `->`, `⇒`), when an arrow marks the first output header (`→ fee`), or when the caption right above it says so (`Decision table: fee`, `判定表: 手数料`).

```markdown
Decision table: fee

| plan | amount  | → | fee |
|------|---------|---|-----|
| Free | 0..=999 | → | 0   |
| Free | >= 1000 | → | 50  |
| Pro  | -       | → | 0   |
| Team | -       | → | 0   |
```

Cells may be:

| Cell | Meaning |
|---|---|
| `-`, `*`, `any`, `—`, `(任意)`, empty input cell | anything |
| `42`, `1,000`, `¥1,000`, `500ms` | an exact integer (units must agree within a column: `RB0509`) |
| `0..=999`, `0〜999`, `0-999`, `1,000以上`, `999以下`, `>= 1000`, `< 10`, `10未満`, `10 to 20` | a range |
| `Free`, `無料`, `無料 (Free)` | an enum value |
| `Free, Pro`, `Free \| Pro` | either value |
| `yes`/`no`, `true`/`false`, `○`/`×`, `はい`/`いいえ` | a boolean |
| `` `amount % 2 == 0` `` | a raw meta-lang expression |

meta-lang then **proves** three things:

- **complete**: every input matches a row. If not, `RB0501` names an input that no row covers.
- **consistent**: no input matches two rows with different outcomes. If two rows conflict, `RB0502` names the input and both rows.
- **no dead rows**: in first-match tables, every row can apply (`RB0503`).

It also checks outputs against their declared types (`RB0504`).

Rows are disjoint by default. To let the first matching row win, write `Policy: first match` (`評価順: 上から`) next to the table.

Column types come from, in order:

1. an annotation in the header: `amount (0..=10000)`, `plan (p: Plan)`;
2. a declared type with the same name;
3. a numeric constraint in the prose about the same subject;
4. the table's own values.

A unit in parentheses (`weight (g)`, `timeout (ms)`) is a unit, not a name.

### Testing the implementation against the table

A proof shows that the table is right. `Bind:` shows that the code does what the table says. Under the requirement, name a command that answers for one input. rubicon substitutes the column identifiers, and the gate runs the command for every test vector meta-lang derived from the table:

```markdown
- **EXIT-001** `rubicon check` MUST exit with the code in this table.
  - Bind: `cli "sh scripts/exit-code.sh {errors} {warnings} {strict}"`
```

The command prints the expected output (`1`, `Approved`, `true`, or JSON). A mismatch names the row and the input: `` `exit` row 3: (errors: false, warnings: true, strict: false) expected `1`, got `0` ``. `Bind: `json "python3 fee.py"`` sends every vector as JSON on stdin instead. rubicon's own [SPEC.md](../SPEC.md) binds its exit-code table to the real binary this way.

## State machines

Write a transition table, a Mermaid `stateDiagram`, or both:

```markdown
Initial: Draft
Terminal: Shipped, Cancelled

| From | Event | To | Guard |
|---|---|---|---|
| Draft | submit | AwaitingPayment | |
| AwaitingPayment | pay | Paid | |
| AwaitingPayment | cancel | Cancelled | |
| Paid | ship | Shipped | |
```

The header words are flexible: `From / Event / To / Guard`, `State / Trigger / Next`, `現在の状態 / イベント / 次の状態 / 条件`, `遷移元 / 操作 / 遷移先`.

In Mermaid, `[*] --> X` sets the initial state and `X --> [*]` marks X as terminal.

rubicon finds unreachable states (`RB0602`), and dead ends with the path that reaches them (`RB0603`). It also finds the same event leading to two states from one state (`RB0601`), terminal states with outgoing transitions (`RB0606`), and initial or terminal states that are not in the table (`RB0604`, `RB0607`). meta-lang proves deadlock freedom over the full state space and finds a witness that reaches each state.

### Events the table does not mention

A state machine rarely says what happens when `pay` arrives while the order is still a Draft. rubicon lists such combinations as a note (`RB0608`), leaving out terminal states. Add the missing transitions, or close all remaining blanks at once, next to the table:

```markdown
Otherwise: reject
```

The value is `reject` or `ignore` (`それ以外: 拒否` / `無視`). It is kept in the IR, and the negative test vectors expect it.

### Forbidden states

A requirement that forbids a state is decided against the machine:

```markdown
- **ORD-002** A Cancelled order MUST NOT become Shipped.
- **ORD-003** A Cancelled order MUST NOT directly become Paid.
- **ORD-004** 取消の注文は出荷済みになってはならない。
```

By default every path counts, however many states lie between. `directly` (`直接`) forbids only the single transition. If a path exists, rubicon reports the shortest one (`RB0605`). If every path depends on a guard, it cannot decide and says so in a note.

The sentence has to fit the form: a state, at most one word for the thing that has it, `MUST NOT become` (`move to`, `return to`, `move from A to B`, …) and another state. With a condition (`unless an admin approves`) or an exception in the next sentence (`However, …`) it is an ordinary requirement, which stays unverified until you give it a check.

### Testing the implementation against the machine

`Bind:` works here too, when the requirement has no decision table with a single output. meta-lang sends each trace as JSON on stdin and compares every step:

```markdown
- **ORD-001** An Order MUST move only along these transitions.
  - Bind: `json "python3 order.py"`
```

```json
{"protocol": "meta-machine/v1", "machine": "Orders", "steps": [{"action": "submit", "args": {}}, {"action": "ship", "args": {}}]}
```

Start from the initial state and answer with one entry per step. A step the machine does not allow is `"ok": false` and leaves the state unchanged:

```json
{"steps": [{"ok": true, "state": {"status": "Waiting"}}, {"ok": false, "state": {"status": "Waiting"}}]}
```

`rubicon emit spec.md --to meta` shows the names of the machine, its states and its actions.

## Numeric constraints

Bounds in normative sentences are extracted and compared across the whole document:

```markdown
- **SEC-001** Passwords MUST be at least 12 characters.
- **SEC-002** パスワードは8文字以下とする。      ← RB0701: no value satisfies both
- **PERF-001** The API MUST respond within 2 seconds.
- **PERF-002** The API MUST NOT take longer than 3000 ms.   ← compatible (2 s = 2000 ms)
```

rubicon recognizes `at least / at most / within / up to / no more than / exceed / between … and …` and `以上 / 以下 / 未満 / 超 / 以内 / 〜 / 最大 / 最小`, with units in the families time (ms, s, min, h, 日), size (B, KB, MB, GB), characters, times, yen and percent. A negation flips the bound (`MUST NOT exceed 30 s` means `≤ 30 s`).

A bound on a value that a decision table outputs is also compared with every row of that table:

```markdown
- **FEE-002** The fee MUST be at most 40.      ← RB0508 if a row outputs 50
```

The subject has to be the name of the output column or of the table. `The fee MUST be at most 40 for Pro users` is conditional, so it is not decided. Nor is a row that computes its output, or a bound in seconds against a column with no unit; those are reported as notes.

Integer constraints also become meta-lang refinement types, so the gate rejects a spec whose bounds admit no value.

## Scenarios and Markdown with Gherkin (MDG)

Give a requirement acceptance criteria with `Given / When / Then` (`前提 / もし / ならば`, `かつ` / `しかし` for And / But):

```markdown
- **PERF-001** The checkout API MUST respond within 500 ms.
  - Acceptance: normal load
    - Given a Merchant on the Pro plan
    - When it requests a payment of 1000 yen
    - Then an authorization result is returned within 500 ms
```

rubicon also supports full **Gherkin** and **Markdown with Gherkin (MDG)** — inside `.md`, `.feature.md`, `.feature` files, or ```` ```gherkin ```` blocks:

- Headings: `# Feature:`, `## Rule:` (`ルール:`), `### Background:` (`背景:`), `### Scenario:` (`シナリオ:`), `### Scenario Outline:` (`シナリオアウトライン:`), `#### Examples:` (`例:`).
- Tags: `` `@smoke` `@negative` `` (MDG backtick tags) or `@smoke @negative` above a heading or scenario.
- Step arguments: a GFM pipe table indented under a step becomes a **DataTable**, and a fenced code block indented under a step becomes a **DocString** (with optional media type).
- Multi-language dialects: `# language: ja` (plus `en`, `fr`, `de`, `es`, `pt`, `zh-CN`, `zh-TW`, `ko`, `it`, `ru`) inside `.feature` files and ```` ```gherkin ```` blocks.

```markdown
## Rule: Plan fees

`@smoke`
### Scenario Outline: Fee for <plan>

- Given a Merchant on <plan>
- When charging <amount> yen
- Then the fee is <fee> yen

`@positive`
#### Examples: Standard tiers

| plan | amount | fee |
|---|---|---|
| Free | 999 | 0 |
| Free | 1000 | 50 |

`@negative`
#### Examples: Out of bounds

| plan | amount | fee |
|---|---|---|
| Enterprise | 500 | 0 |
```

### Validating examples against your formal contract

When an `Examples:` table's headers match a decision table, state machine, or declared type in the same spec, rubicon validates every row deterministically:

- `RB0801` / `RB0802`: missing `Then` or missing `When`.
- `RB0803`: `Scenario Outline` without an `Examples:` table or with zero data rows.
- `RB0804`: `<placeholder>` missing from `Examples:` headers, or an unused column.
- `RB0805`: duplicate scenario name in the same scope, or malformed `@tag`.
- `RB0806`: a concrete example row **contradicts** a decision table or state machine (for example, `| Free | 1000 | 0 |` when the decision table produces `50`).
- `RB0807`: a positive example uses a value outside a declared enum or integer range. Tag intentional invalid cases `@negative` (or `@invalid` / `@error`) — rubicon then verifies those cases really are rejected.
- `RB0808`: Gherkin syntax error (unknown `# language:`, ragged table row, unclosed DocString, misplaced `Background:` or `Examples:`).

Compile scenarios into executable Cucumber **Pickles** (inheriting `Background` steps, merging tags, expanding every `Scenario Outline` row) and filter with `@cucumber/tag-expressions`:

```sh
rubicon emit spec.md --to gherkin --tags "@smoke and not @wip"
rubicon emit spec.md --to pickles --tags "@smoke and not @wip"
```

## Generative test vectors

From every decision table, state machine and numeric constraint, rubicon synthesizes deterministic **positive**, **boundary (BVA)** and **negative** test vectors:

- **Decision tables**: exact boundaries (`min`, `min+1`, `max-1`, `max`) for every range, every enum variant and boolean branch, plus out-of-domain negative inputs (`min-1`, `max+1`, `__INVALID__`).
- **State machines**: shortest paths from the initial state achieving 100% transition coverage and terminal reachability, plus negative vectors for every disallowed `(state, event)` pair (including terminal states), expecting `reject`, or `ignore` when the spec says `Otherwise: ignore`.
- **Numeric constraints**: boundary values at `lo-1`, `lo`, `hi`, `hi+1`.

```sh
rubicon emit spec.md --to vectors                    # JSON (rubicon.vectors/v1)
rubicon emit spec.md --to vectors --only-positive    # positive & boundary only
rubicon emit spec.md --to gherkin --synthesize       # materialized Scenario Outlines + Examples
```

## Which requirements count as proved

A proof shows that a table is complete or that a machine has no dead end. It says nothing about an unrelated sentence above the table. A requirement is **proved** when each of its normative sentences

- points at the table or state machine attached to it (`MUST follow this decision table`, `次の遷移表に従わなければならない`), or is the positive statement that the model is nested under;
- or was itself decided against a model, as in [Forbidden states](#forbidden-states).

When a table follows a list of requirements, it belongs to the one that points at it. Without such a requirement it belongs to the last one.

## Mutation testing (`rubicon mutate`)

Coverage says that a check is attached to a requirement. It does not say that the check would notice a mistake. `rubicon mutate` changes the models one step at a time and lists the changes that nothing notices:

| Change | Example |
|---|---|
| move a boundary by one | `>= 1000` → `>= 1001` (and `0..=999` → `0..=1000`) |
| change an output | `50` → `51`, `true` → `false`, `Approved` → `Rejected` |
| delete a transition | `Waiting --cancel--> Cancelled` |

```sh
rubicon mutate spec.md
rubicon mutate spec.md --only FEE-001 --format json   # rubicon.mutate/v1
```

A change is caught by a `Bind:` vector, a concrete `Examples:` row, another requirement (`RB0508`, `RB0605`) or the proof itself (deleting the only way out of a state is a dead end). The exit code is 1 when a change survives.

The `Bind:` commands run once, against the unmodified spec. Once they pass, the implementation is known to agree with the spec on every vector, so a change is caught exactly when it alters the answer to one of them, and no command has to run again. `Verify:` commands are not run, because their outcome does not depend on the tables. A test suite that pins the same values is therefore not credited; `Bind:` is what connects a table to the code.

## Backward compatibility (`rubicon compat`)

Check whether editing a spec breaks existing consumers or implementations:

```sh
rubicon compat old.md new.md
rubicon compat spec.md --base main                   # compare against a git ref (offline)
rubicon compat spec.md --base main --format markdown # PR comment summary
```

Compatibility follows contravariant-input / covariant-output contract rules:

| Code | Impact | What changed |
|---|---|---|
| `BC0101`–`BC0105` | breaking | type removed, kind changed, enum variant removed, enum variant added to an output type, input integer range narrowed, output range widened |
| `BC0106` | compatible | input enum variant added or input integer range widened |
| `BC0201`–`BC0203` | breaking | decision table removed, signature changed, or **behavior changed** (every old partition & boundary input is evaluated against both tables; counterexamples are reported) |
| `BC0301`–`BC0305` | breaking | state machine removed, initial state changed, state/transition/terminal removed, or transition retargeted |
| `BC0306` | compatible | new state or transition added |
| `BC0401`–`BC0402` | breaking | numeric constraint tightened or unit family changed |
| `BC0501`–`BC0503` | breaking | mandatory requirement removed, polarity flipped (`MUST` ↔ `MUST NOT`), or strengthened (`MAY`/`SHOULD` → `MUST`) |
| `BC0504` | warning | mandatory requirement weakened (fails with `--strict`) |
| `BC0505` | compatible | new requirement added |

Exit codes: `0` backward-compatible, `1` breaking changes (or warnings with `--strict`), `2` usage/I/O/git error.

## Worker loop, contract locks, and verification spectrum

Combine Markdown specifications with deterministic orchestration (`rubicon loop`), cryptographic contract locks (`rubicon lock`), git pinning (`--pin`), and promotion (`rubicon promote`):

```sh
# 1. Lock the spec, generated gate, locked test globs, and Lean 4 theorem statements:
rubicon lock specs/

# 2. Iterate any AI agent or script until all checks pass (bounded + stuck-detected + tamper-proof):
rubicon loop specs/checkout.md --pin --format jsonl

# 3. Promote a completed worker spec to a permanent CI verify/gate spec:
rubicon promote specs/checkout.md --output specs/checkout-ci.md --archive

# 4. Run in CI (auto-filters heavy & manual criteria when CI=true):
rubicon gate specs/checkout-ci.md --pin --lock --auto
```

Environment variables provided by rubicon:

| Variable | Consumer | Contents |
|---|---|---|
| `RUBICON_WORKER_PROMPT` | Worker (when `worker_prompt` / `--prompt` set) | Base prompt plus `## Previous failures (iteration N)` on retries |
| `RUBICON_WORKER_ITERATION` | Worker | 1-based current iteration number |
| `RUBICON_WORKER_FAILURES_FILE` | Worker | Path to JSON file listing failing criteria and details |
| `RUBICON_REVIEW_PROMPT` | External reviewer (`Review:`) | Requirement review prompt |
| `RUBICON_REVIEW_SYSTEM_PROMPT` | External reviewer (`Review:`) | Instructions requiring a trailing ```` ```json\n{"pass": true/false}\n``` ```` verdict |

## `.rubiconignore`

Place a `.rubiconignore` file at the repository root (or inside a spec directory) to exclude paths from recursive discovery (`rubicon check`, `rubicon lock`). Supports `#` comments, `*`, `?`, `[abc]`, `[!abc]`, `[a-z]`, and `!` negation (last matching pattern wins):

```gitignore
# Exclude scratch and archived specs
archive/
wip/
*.draft.md
!important.draft.md
```

## Raw meta-lang

When conventions are not enough, write meta-lang directly in a ```` ```meta ```` block. A block under a requirement belongs to that requirement. Top-level items (`type`, `fn`) go before the spec block. `req`, `protect` and similar go inside it.

````markdown
- **REL-001** Production deployments MUST have two approvals; hotfixes one.

```meta
law NoBypass {
  forall h in Bool: required(Production, h) >= 1
}
```
````

A block that contains a complete program (`spec name { … }`) is compiled on its own. Mark illustrative snippets with ```` ```meta example ```` (or `ignore`) to leave them out of the gate.

## Identifiers and Japanese labels

meta-lang identifiers are ASCII. rubicon keeps your labels in the Markdown, in the IR and in every message, and maps them to identifiers in the generated gate:

- `無料 (Free)` uses `Free`;
- a Japanese label without an alias gets a stable synthetic name (`Type1`, `Type1_1`, `in2`), and the gate gets a comment that maps it back.

Counterexamples are translated back, so a missing case reads `(プラン: チーム, 契約月数: 0)`, not `(in1: Team, in2: 0)`.

## Suppressing findings

```markdown
<!-- rubicon-disable-next-line RB0301 -->
- **UX-004** The page MUST load quickly.

- **UX-005** … <!-- rubicon-disable-line RB0306 -->

<!-- rubicon-disable RB0402 RB0404 -->
…
<!-- rubicon-enable -->
```

Omit the codes to silence every rule. `disable: [RB0402]` in the front matter applies to the whole file. Suppressed findings still count in `--format json` (`suppressed`), so they stay visible in reviews.
