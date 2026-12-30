//! # rubicon
//!
//! Cross from prose to proof. rubicon reads a natural-language Markdown
//! specification, checks its logical structure (ids, obligations, references,
//! contradictions, untestable wording, terminology), lifts it into structured
//! primary data (a deterministic JSON IR), and compiles that data into a
//! [meta-lang](https://github.com/karamage/meta-lang) Quality Gate whose
//! decision tables and state machines are proved before any code runs.

// Extraction passes tuples of labels and lines between stages; naming each
// one would add types without adding meaning.
#![allow(clippy::type_complexity)]

pub mod analyze;
pub mod claims;
pub mod compat;
pub mod contract;
pub mod diag;
pub mod extract;
pub mod formal;
pub mod frontmatter;
pub mod gate;
pub mod gherkin;
pub mod ident;
pub mod ignore;
pub mod integrity;
pub mod ir;
pub mod lexicon;
pub mod lint;
pub mod lock;
pub mod markdown;
pub mod mutate;
pub mod promote;
pub mod report;
pub mod rules;
pub mod scenes;
pub mod source;
pub mod state_machine;
pub mod text;
pub mod vectors;
pub mod verifier;
pub mod worker_loop;
