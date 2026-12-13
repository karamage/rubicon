//! Run the generated gate with meta-lang's own engine (same verdicts as
//! `meta check`), in-process: one binary from Markdown to exit code.

use std::path::Path;

use meta_lang::engine::{self, Options};
use meta_lang::report::{self, Format, RenderOptions};

pub struct GateOptions {
    pub format: Format,
    pub color: bool,
    pub strict: bool,
    pub static_only: bool,
    pub base: Option<String>,
    pub allow_ruler_changes: bool,
}

/// Returns (rendered report, exit code: 0 pass, 1 fail, 2 spec error).
pub fn run(meta_path: &Path, opts: &GateOptions) -> (String, u8) {
    let loaded = match meta_lang::driver::load(meta_path, None) {
        Ok(l) => l,
        Err(e) => return (format!("error: {e}\n"), 2),
    };
    let compiled = loaded.compile();
    if compiled.has_errors() {
        let text = report::render_diagnostics(&compiled.diagnostics, &loaded.src, opts.format, opts.color);
        return (text, 2);
    }
    let gate = compiled.gate.expect("compiled without errors");
    let eopts = Options {
        root: loaded.root.clone(),
        spec_rel: loaded.spec_rel.clone(),
        base: opts.base.clone(),
        only: Vec::new(),
        fail_fast: false,
        allow_ruler_changes: opts.allow_ruler_changes,
        strict: opts.strict,
        only_new: false,
        skip_exec: opts.static_only,
    };
    let rep = engine::run(&gate, &eopts);
    let text = report::render(
        &rep,
        opts.format,
        &RenderOptions {
            color: opts.color,
            verbose: false,
        },
    );
    (text, if rep.passed { 0 } else { 1 })
}
