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

## Previewing GitHub Pages

Serve the bilingual site over HTTP so the playground worker can load WebAssembly.
Build it from the repository root with the stable Rust toolchain. The generated
binary is ignored by Git and rebuilt by the Pages workflow.

```sh
rustup target add wasm32-wasip1 --toolchain stable
cargo +stable build --locked --release --target wasm32-wasip1 --example playground
cp target/wasm32-wasip1/release/examples/playground.wasm site/assets/
node scripts/check-playground.mjs  # Node.js 22+
python3 -m http.server 8765 --bind 127.0.0.1 --directory site
```

Visit [English](http://127.0.0.1:8765/) or [日本語](http://127.0.0.1:8765/ja/).
Rebuild and copy the binary after changing Rust sources. The playground runs
in-memory analysis only. It has no filesystem or command execution access.
