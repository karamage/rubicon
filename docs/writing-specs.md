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
- [Scenarios](#scenarios)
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
| Bind | `Bind`, `Conformance` · `照合`, `実装照合` | tests the requirement's decision table against the implementation (see [Decision tables](#decision-tables)) |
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

## Numeric constraints

Bounds in normative sentences are extracted and compared across the whole document:

```markdown
- **SEC-001** Passwords MUST be at least 12 characters.
- **SEC-002** パスワードは8文字以下とする。      ← RB0701: no value satisfies both
- **PERF-001** The API MUST respond within 2 seconds.
- **PERF-002** The API MUST NOT take longer than 3000 ms.   ← compatible (2 s = 2000 ms)
```

rubicon recognizes `at least / at most / within / up to / no more than / exceed / between … and …` and `以上 / 以下 / 未満 / 超 / 以内 / 〜 / 最大 / 最小`, with units in the families time (ms, s, min, h, 日), size (B, KB, MB, GB), characters, times, yen and percent. A negation flips the bound (`MUST NOT exceed 30 s` means `≤ 30 s`).

Integer constraints also become meta-lang refinement types, so the gate rejects a spec whose bounds admit no value.

## Scenarios

Give a requirement acceptance criteria with `Given / When / Then` (`前提 / もし / ならば`, `かつ` for And):

```markdown
- **PERF-001** The checkout API MUST respond within 500 ms.
  - Acceptance: normal load
    - Given a Merchant on the Pro plan
    - When it requests a payment of 1000 yen
    - Then an authorization result is returned within 500 ms
```

A ```` ```gherkin ```` block under a requirement works too. A scenario without `Then` is an error (`RB0801`), and one without `When` is a warning (`RB0802`). `rubicon emit --to gherkin` writes the scenarios as a `.feature` file, in Japanese Gherkin when the spec is Japanese.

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
