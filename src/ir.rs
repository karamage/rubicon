//! The structured primary data a Markdown spec is lifted into.
//!
//! This is the single source of truth every "scene" renders from: the
//! meta-lang Quality Gate, the JSON IR, Gherkin features, the traceability
//! matrix and the reports. It is deterministic: the same Markdown always yields
//! byte-identical JSON (no timestamps, stable ordering).

use serde::Serialize;
use std::collections::BTreeMap;

use crate::diag::Lang;
use crate::lexicon::Strength;

pub const SCHEMA: &str = "rubicon.spec/v1";

#[derive(Clone, Debug, Serialize)]
pub struct Spec {
    pub schema: &'static str,
    pub source: SourceInfo,
    pub meta: SpecMeta,
    pub sections: Vec<Section>,
    pub glossary: Vec<Term>,
    pub types: Vec<TypeDef>,
    pub requirements: Vec<Requirement>,
    /// Normative sentences that carry no requirement id.
    pub statements: Vec<Statement>,
    pub decisions: Vec<Decision>,
    pub machines: Vec<Machine>,
    pub constraints: Vec<Constraint>,
    /// Requirement sentences decided against the tables and state machines.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub claims: Vec<Claim>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub backgrounds: Vec<Background>,
    pub scenarios: Vec<Scenario>,
    pub references: Vec<Reference>,
    /// meta-lang written directly in the Markdown (inline checks and ```meta blocks).
    pub embedded: Vec<Embedded>,
    pub metrics: Metrics,
}

#[derive(Clone, Debug, Serialize)]
pub struct SourceInfo {
    pub path: String,
    pub sha256: String,
    pub lines: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Schedule {
    /// Runs everywhere: CI, pre-push hooks, local dev (`--auto`, `--extended`, `--full`).
    Always,
    /// Resource-heavy (e.g. independent agent review): skipped in `--auto`, included in `--extended` and `--full`.
    Heavy,
    /// Interactive / manual sign-off: skipped in `--auto` and `--extended`, included in `--full`.
    Manual,
}

impl Schedule {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "always" | "常時" => Some(Schedule::Always),
            "heavy" | "拡張" => Some(Schedule::Heavy),
            "manual" | "手動" => Some(Schedule::Manual),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Schedule::Always => "always",
            Schedule::Heavy => "heavy",
            Schedule::Manual => "manual",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkerSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workdir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_iterations: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stuck_threshold: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProofRef {
    pub prover: String,
    pub target: String,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PropertyCheck {
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReviewCriterion {
    pub prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HumanCriterion {
    pub instruction: String,
    pub line: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct SpecMeta {
    /// meta-lang `spec` name.
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub tier: String,
    pub lang: Lang,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub protect: Vec<String>,
    /// Default `trace` globs applied to every requirement.
    pub trace: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_coverage: Option<u32>,
    /// Where `rubicon build` writes the gate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gate: Option<String>,
    pub disable: Vec<String>,
    /// Optional worker-loop configuration (`rubicon loop`, stripped by `rubicon promote`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker: Option<WorkerSpec>,
    /// Default external reviewer shell command for `Review:` criteria.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_command: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Section {
    pub anchor: String,
    pub title: String,
    pub level: u8,
    pub line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Term {
    pub term: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub definition: String,
    pub line: usize,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Variant {
    pub label: String,
    pub ident: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TypeKind {
    Enum {
        variants: Vec<Variant>,
    },
    Int {
        #[serde(skip_serializing_if = "Option::is_none")]
        min: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        max: Option<i64>,
    },
    Bool,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Written in a types section or a column annotation.
    Declared,
    /// Inferred from the values of one table.
    Inferred,
    /// Derived from numeric constraints in the prose.
    Constraint,
}

#[derive(Clone, Debug, Serialize)]
pub struct TypeDef {
    pub name: String,
    pub ident: String,
    #[serde(flatten)]
    pub kind: TypeKind,
    pub line: usize,
    pub origin: Origin,
}

/// How strongly a requirement is backed by a deterministic check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verification {
    /// Nothing can fail when the requirement is broken.
    None,
    /// A test that mentions the requirement id must exist (`trace`).
    Traced,
    /// A static or command check runs in the gate.
    Checked,
    /// A formal model (decision table, state machine, law) is proved.
    Proved,
}

#[derive(Clone, Debug, Serialize)]
pub struct Requirement {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strength: Option<Strength>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyword: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<usize>,
    pub line: usize,
    pub end_line: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rationale: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub traces: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub depends: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    /// meta-lang `bind` targets that test this requirement's decision tables
    /// against the implementation.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub binds: Vec<String>,
    /// Explicit execution schedule override (`always`, `heavy`, `manual`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Schedule>,
    /// Explicit documented skip reason (never silent).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip: Option<String>,
    /// Contract lock glob patterns (`Lock:`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<String>,
    /// Property-based test commands (`Property:`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<PropertyCheck>,
    /// External formal proof targets (`Proof:`, e.g. `lean4 Module.theorem`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub proofs: Vec<ProofRef>,
    /// Independent external agent review prompts (`Review:`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<ReviewCriterion>,
    /// Interactive human sign-off instructions (`Human:`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub humans: Vec<HumanCriterion>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub machines: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scenarios: Vec<usize>,
    pub verification: Verification,
    /// Heading-style requirement (`### PAY-001 ...`) rather than a list item.
    #[serde(skip)]
    pub heading_level: Option<u8>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Statement {
    pub text: String,
    pub strength: Strength,
    pub keyword: String,
    pub line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<usize>,
}

/// One cell of a decision table, normalized.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Pattern {
    Any,
    Int {
        value: i64,
    },
    Bool {
        value: bool,
    },
    Enum {
        label: String,
        ident: String,
    },
    Str {
        value: String,
    },
    Range {
        #[serde(skip_serializing_if = "Option::is_none")]
        min: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        max: Option<i64>,
    },
    Alt {
        of: Vec<Pattern>,
    },
    /// A raw meta-lang expression written in backticks.
    Expr {
        source: String,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct Cell {
    pub raw: String,
    #[serde(flatten)]
    pub pattern: Pattern,
}

#[derive(Clone, Debug, Serialize)]
pub struct Column {
    pub label: String,
    pub ident: String,
    /// meta-lang type expression of the column.
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DecisionRow {
    pub line: usize,
    pub inputs: Vec<Cell>,
    pub outputs: Vec<Cell>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VerdictStatus {
    /// Exhaustively proved by meta-lang.
    Proved,
    /// Checked within bounds or on a sample.
    Bounded,
    /// meta-lang found a counterexample.
    Failed,
    /// Not handed to meta-lang (the table could not be typed).
    Skipped,
}

#[derive(Clone, Debug, Serialize)]
pub struct Verdict {
    pub status: VerdictStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Decision {
    pub name: String,
    pub ident: String,
    pub line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<usize>,
    pub inputs: Vec<Column>,
    pub outputs: Vec<Column>,
    pub rows: Vec<DecisionRow>,
    pub policy: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// Nested under its requirement (list item or heading) rather than
    /// attached to the nearest one above it.
    #[serde(skip)]
    pub nested: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Transition {
    pub from: String,
    pub event: String,
    pub event_ident: String,
    pub to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guard: Option<String>,
    pub line: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct Machine {
    pub name: String,
    pub ident: String,
    pub line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<usize>,
    /// Ident of the enum holding the states.
    pub state_type: String,
    pub states: Vec<Variant>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial: Option<String>,
    pub terminal: Vec<String>,
    pub transitions: Vec<Transition>,
    /// `table` or `mermaid`.
    pub source: String,
    /// What happens to an event the state has no transition for (`Otherwise:`):
    /// `reject` or `ignore`. Absent when the spec does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub otherwise: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// Line declaring the initial state (if any) and whether it was assumed.
    #[serde(skip)]
    pub initial_line: Option<usize>,
    #[serde(skip)]
    pub initial_assumed: bool,
    /// See [`Decision::nested`].
    #[serde(skip)]
    pub nested: bool,
}

/// A requirement sentence whose wording rubicon can decide against a model in
/// the same document.
#[derive(Clone, Debug, Serialize)]
pub struct Claim {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    pub text: String,
    pub line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strength: Option<Strength>,
    #[serde(flatten)]
    pub kind: ClaimKind,
    pub status: ClaimStatus,
    /// The counterexample, or why the claim is undecided.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClaimKind {
    /// `A … MUST NOT become B`: no path (or no single transition when
    /// `direct`) leads from one state to the other.
    NeverBecomes {
        /// Index into `machines`.
        machine: usize,
        from: String,
        to: String,
        direct: bool,
    },
    /// `X MUST be at most N`: no row outputs a value outside the bounds.
    OutputBound {
        /// Index into `decisions`.
        decision: usize,
        /// Index into the table's outputs.
        output: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        lower: Option<Bound>,
        #[serde(skip_serializing_if = "Option::is_none")]
        upper: Option<Bound>,
        #[serde(skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClaimStatus {
    Proved,
    Violated,
    /// Recognized, but it depends on something the model does not decide
    /// (a guard, an expression, an unstated unit).
    Undecided,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Bound {
    pub value: f64,
    pub inclusive: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Constraint {
    pub subject: String,
    /// Normalized key constraints are grouped by.
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lower: Option<Bound>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upper: Option<Bound>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Bounds expressed in the canonical unit of the unit family (ms, bytes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canonical_unit: Option<String>,
    pub text: String,
    pub line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ExampleRow {
    pub line: usize,
    pub cells: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ExampleTable {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub line: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub headers: Vec<String>,
    pub rows: Vec<ExampleRow>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct StepDataTable {
    /// 0-based index into the scenario's flattened steps (given, then when, then then).
    pub step_index: usize,
    pub line: usize,
    pub rows: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct StepDocString {
    /// 0-based index into the scenario's flattened steps (given, then when, then then).
    pub step_index: usize,
    pub line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    pub content: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Background {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    pub line: usize,
    pub steps: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Scenario {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub outline: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub given: Vec<String>,
    pub when: Vec<String>,
    pub then: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<ExampleTable>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub data_tables: Vec<StepDataTable>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub doc_strings: Vec<StepDocString>,
}

impl Scenario {
    pub fn step_count(&self) -> usize {
        self.given.len() + self.when.len() + self.then.len()
    }

    pub fn is_negative_tagged(&self) -> bool {
        self.tags.iter().any(|t| is_negative_tag(t))
    }
}

pub fn is_negative_tag(tag: &str) -> bool {
    let t = tag.trim().trim_start_matches('@').to_lowercase();
    matches!(
        t.as_str(),
        "negative" | "invalid" | "error" | "reject" | "rejected" | "out-of-bounds" | "out_of_bounds" | "boundary-negative" | "異常系" | "不正" | "エラー"
    )
}

#[derive(Clone, Debug, Serialize)]
pub struct Reference {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub target: String,
    /// `requirement` or `anchor`.
    pub kind: String,
    pub line: usize,
    pub resolved: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EmbeddedScope {
    /// Top-level items (`type`, `fn`, `let`) placed before the spec block.
    Top,
    /// Items placed in the spec body.
    Spec,
    /// Items placed inside a requirement.
    Requirement,
    /// A complete meta-lang program (`spec … { … }`), compiled on its own.
    Program,
}

#[derive(Clone, Debug, Serialize)]
pub struct Embedded {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement: Option<String>,
    pub source: String,
    pub line: usize,
    /// `inline` (a code span in a `Verify:` clause) or `block` (```meta).
    pub kind: String,
    pub scope: EmbeddedScope,
    /// Whether the snippet declares a formal model (law, decision, machine).
    pub formal: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct VerificationCounts {
    pub proved: usize,
    pub checked: usize,
    pub traced: usize,
    pub none: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Metrics {
    pub requirements: usize,
    pub by_strength: BTreeMap<String, usize>,
    /// Requirements plus normative statements without an id.
    pub normative: usize,
    pub unidentified: usize,
    pub decisions: usize,
    pub machines: usize,
    pub constraints: usize,
    pub scenarios: usize,
    pub terms: usize,
    pub verification: VerificationCounts,
    /// Share of normative statements a deterministic check can fail (0-100).
    pub coverage: u32,
}
