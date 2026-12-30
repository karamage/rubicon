//! Browser interface to the same in-memory analysis used by rubicon check.
#![cfg(target_arch = "wasm32")]

use std::{cell::RefCell, path::Path};

use rubicon::analyze::{analyze_source, Options};
use rubicon::diag::Lang;
use rubicon::source::SourceFile;

// One synchronous request per worker. JS writes UTF-8 to the allocated input
// slice, then reads the JSON response from the same buffer after check().
thread_local! {
    static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[no_mangle]
pub extern "C" fn prepare(len: usize) -> *mut u8 {
    BUFFER.with_borrow_mut(|buf| {
        buf.resize(len, 0);
        buf.as_mut_ptr()
    })
}

#[no_mangle]
pub extern "C" fn check(ja: bool) -> usize {
    BUFFER.with_borrow_mut(|buf| {
        let opts = Options {
            lang: Some(if ja { Lang::Ja } else { Lang::En }),
            ..Options::default()
        };
        let source = SourceFile::new("spec.md", String::from_utf8_lossy(buf));
        let analysis = analyze_source(source, Path::new("."), &opts);
        buf.clear();
        serde_json::to_writer(&mut *buf, &(&analysis.diags, &analysis.spec.metrics)).unwrap();
        buf.len()
    })
}

#[no_mangle]
pub extern "C" fn result() -> *const u8 {
    BUFFER.with_borrow(|buf| buf.as_ptr())
}
