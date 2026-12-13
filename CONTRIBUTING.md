# Contributing

rubicon is specified by [SPEC.md](SPEC.md). Run its gate before you open a pull request:

```sh
cargo build
./target/debug/rubicon gate SPEC.md --allow-ruler-changes   # drop the flag once SPEC.md is committed
```

The gate runs rustfmt, clippy, the tests, the examples and the exit-code conformance check.

## Adding or changing a rule

1. Add the rule to `src/rules.rs` (code, severity, English and Japanese title and explanation, a flagged and a fixed example).
2. Emit it from `src/lint.rs`, `src/extract/` or `src/formal.rs`, with English and Japanese messages.
3. Add `tests/fixtures/rules/RBxxxx.md`, a minimal spec that triggers it. A test fails while any rule lacks a fixture.
4. Regenerate the docs: `cargo run -- explain --markdown > docs/rules.md`.

## Snapshots

Golden outputs live in `tests/snapshots/`. After an intended output change:

```sh
UPDATE_SNAPSHOTS=1 cargo test
git diff tests/snapshots   # review every line
```

## Principles

- Deterministic: no timestamps, no randomness, no network, no language models. The same Markdown gives the same bytes.
- Honest: say what was proved, what was only checked, and what was assumed (`RB0507`).
- Quiet on documents that are not specs: precision matters more than recall.
