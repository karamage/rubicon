//! Formally-backed Worker Loop Orchestrator (`rubicon loop`).
//!
//! Drives the pure-core `state_machine::transition` function exclusively:
//! 1. Spawns a user-configured worker (AI coding agent CLI or custom script)
//! 2. Verifies the compiled `meta-lang` Quality Gate + schedule-filtered typed criteria
//! 3. Feeds structured failure context back via `RUBICON_WORKER_PROMPT`,
//!    `RUBICON_WORKER_ITERATION`, and `RUBICON_WORKER_FAILURES_FILE`
//! 4. Checks spec SHA-256 integrity at 3 points per iteration (before worker,
//!    before verify, after verify) + in-memory `rubicon.lock` contract verification
//! 5. Guarantees termination via `max_iterations` and `stuck_threshold`

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::analyze::{self, Analysis, Options};
use crate::diag::Severity;
use crate::gate::{self, GateOptions};
use crate::integrity::{self, PinnedSpec};
use crate::lock::{self, LockFile, DEFAULT_LOCK_FILE};
use crate::state_machine::{self, LoopConfig, LoopContext, LoopEvent, LoopState};
use crate::verifier::{self, CriterionExecution, RunContext, ShellOutcome, VerificationResult};

pub const DEFAULT_WORKER_TIMEOUT_SECS: u64 = 3600;
pub const WORKER_PROMPT_ENV: &str = "RUBICON_WORKER_PROMPT";
pub const WORKER_ITERATION_ENV: &str = "RUBICON_WORKER_ITERATION";
pub const WORKER_FAILURES_FILE_ENV: &str = "RUBICON_WORKER_FAILURES_FILE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopFormat {
    Human,
    Agent,
    Json,
    Jsonl,
}

impl LoopFormat {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "human" | "text" => Some(LoopFormat::Human),
            "agent" | "llm" => Some(LoopFormat::Agent),
            "json" => Some(LoopFormat::Json),
            "jsonl" | "json-lines" | "ndjson" => Some(LoopFormat::Jsonl),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct LoopOptions {
    pub worker_command: String,
    pub worker_prompt: Option<String>,
    pub workdir: PathBuf,
    pub worker_timeout_secs: u64,
    pub config: LoopConfig,
    pub format: LoopFormat,
    pub color: bool,
    pub context: RunContext,
    pub pin: bool,
    pub no_lock: bool,
    pub lock_path: PathBuf,
    pub strict: bool,
    pub static_only: bool,
    pub base: Option<String>,
    pub allow_ruler_changes: bool,
    pub analyze_opts: Options,
}

/// Pure prompt builder: returns `base_prompt` unchanged when `failures` is empty;
/// appends a structured `## Previous failures (iteration N)` section otherwise.
pub fn build_prompt(base_prompt: &str, failures: &[CriterionExecution], iteration: usize) -> String {
    if failures.is_empty() {
        return base_prompt.to_string();
    }
    let mut out = format!(
        "{base_prompt}\n\n## Previous failures (iteration {iteration})\n\nThe following criteria failed. Fix the implementation (never edit the spec, gate, or locked tests):\n\n"
    );
    for f in failures {
        out.push_str(&format!("- {}: {}\n", f.description, f.details));
    }
    out
}

fn write_failures_file(failures: &[CriterionExecution], iteration: usize) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir();
    let path = dir.join(format!("rubicon-failures-{}-{iteration}.json", std::process::id()));
    let entries: Vec<serde_json::Value> = failures
        .iter()
        .map(|f| {
            json!({
                "requirement": f.requirement,
                "kind": f.kind,
                "description": f.description,
                "result": f.result,
                "details": f.details,
            })
        })
        .collect();
    let body = serde_json::to_string_pretty(&entries).unwrap_or_else(|_| "[]".to_string());
    std::fs::write(&path, body).map_err(|e| format!("cannot write failures file `{}`: {e}", path.display()))?;
    Ok(path)
}

fn emit_jsonl(val: &serde_json::Value) {
    println!("{}", serde_json::to_string(val).unwrap());
}

fn paint(color: bool, code: &str, s: &str) -> String {
    if color {
        format!("\x1b[{code}m{s}\x1b[0m")
    } else {
        s.to_string()
    }
}

fn gate_path_for(a: &Analysis, spec_path: &Path) -> PathBuf {
    if let Some(g) = &a.spec.meta.gate {
        spec_path.parent().unwrap_or(Path::new(".")).join(g)
    } else {
        spec_path.with_extension("meta")
    }
}

/// Run the worker loop for `spec_path`. Returns exit code:
/// 0 = passed, 1 = failed (stuck / max iterations), 2 = usage / spec / integrity error.
pub fn run(spec_path: &Path, opts: &LoopOptions) -> Result<u8, String> {
    let pinned = PinnedSpec::pin(spec_path)?;
    let analysis = analyze::analyze_file(spec_path, &opts.analyze_opts)?;

    let formal_errors: Vec<_> = analysis
        .diags
        .iter()
        .filter(|d| d.severity == Severity::Error && (d.code.starts_with("RB09") || d.code.starts_with("RB05") || d.code.starts_with("RB06")))
        .collect();
    if !formal_errors.is_empty() {
        return Err(format!(
            "spec `{}` has {} formal error(s); fix them before running `rubicon loop`",
            spec_path.display(),
            formal_errors.len()
        ));
    }

    // Ensure generated gate exists before iteration 1 (so workers don't need to touch it).
    let target_gate = gate_path_for(&analysis, spec_path);
    let existing_gate = std::fs::read_to_string(&target_gate).unwrap_or_default();
    if existing_gate != analysis.generated.text {
        std::fs::write(&target_gate, &analysis.generated.text).map_err(|e| format!("cannot write `{}`: {e}", target_gate.display()))?;
    }

    // Load contract lock ONCE into memory (TOCTOU & anti-tamper protection).
    let lock_file: Option<LockFile> = if opts.no_lock { None } else { lock::read_lock_file(&opts.lock_path)? };
    let project_root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    let spec_name = analysis.spec.meta.name.clone();
    let typed_criteria = verifier::filter_by_schedule(&verifier::collect_criteria(&analysis.spec), opts.context);

    let mut state = LoopState::Ready;
    let mut ctx = LoopContext::initial();
    let mut last_failures: Vec<CriterionExecution> = Vec::new();
    let mut last_executions: Vec<CriterionExecution> = Vec::new();

    // Advance Ready -> WorkerRunning(1) via the pure state machine.
    (state, ctx) = state_machine::transition(&opts.config, &state, &ctx, &LoopEvent::Start);

    match opts.format {
        LoopFormat::Jsonl => emit_jsonl(&json!({
            "type": "spec_start",
            "spec": spec_name,
            "mode": "worker_loop",
            "max_iterations": opts.config.max_iterations,
            "stuck_threshold": opts.config.stuck_threshold,
            "lock_active": lock_file.is_some(),
        })),
        LoopFormat::Human => {
            println!("{}", paint(opts.color, "1", &format!("Worker loop: {spec_name}")));
            println!(
                "  max iterations: {}, stuck threshold: {}",
                opts.config.max_iterations, opts.config.stuck_threshold
            );
            if lock_file.is_some() {
                println!("  contract lock: {} (in-memory)", opts.lock_path.display());
            }
            if opts.pin {
                println!("  git pin: enabled (HEAD)");
            }
            println!();
        }
        LoopFormat::Agent | LoopFormat::Json => {}
    }

    while !state.is_terminal() {
        match state.clone() {
            LoopState::WorkerRunning { iteration } => {
                // Integrity checkpoint 1: before spawning worker.
                if let Err(reason) = integrity::verify(&pinned, opts.pin) {
                    (state, ctx) = state_machine::transition(&opts.config, &state, &ctx, &LoopEvent::IntegrityViolation(reason));
                    continue;
                }
                if let Some(lf) = &lock_file {
                    let violations = lock::verify_locks_for_spec(&project_root, lf, spec_path);
                    if !violations.is_empty() {
                        emit_contract_violations(opts, &violations);
                        let reason = format!("contract lock violation: {}", violations.join("; "));
                        (state, ctx) = state_machine::transition(&opts.config, &state, &ctx, &LoopEvent::IntegrityViolation(reason));
                        continue;
                    }
                }

                match opts.format {
                    LoopFormat::Jsonl => emit_jsonl(&json!({ "type": "iteration_start", "iteration": iteration })),
                    LoopFormat::Human => {
                        println!("{}", paint(opts.color, "1", &format!("── Iteration {iteration} ──")));
                        println!("  Running worker...");
                    }
                    LoopFormat::Agent | LoopFormat::Json => {}
                }

                let failures_file = write_failures_file(&last_failures, iteration)?;
                let iter_str = iteration.to_string();
                let failures_path_str = failures_file.to_string_lossy().into_owned();
                let full_prompt = opts.worker_prompt.as_deref().map(|base| build_prompt(base, &last_failures, iteration));

                let mut envs: Vec<(&str, &str)> = vec![(WORKER_ITERATION_ENV, &iter_str), (WORKER_FAILURES_FILE_ENV, &failures_path_str)];
                if let Some(p) = &full_prompt {
                    envs.push((WORKER_PROMPT_ENV, p));
                }

                let worker_outcome = verifier::run_shell_with_timeout(&opts.worker_command, opts.worker_timeout_secs, Some(&opts.workdir), &envs)?;
                let _ = std::fs::remove_file(&failures_file);

                match (&opts.format, &worker_outcome) {
                    (LoopFormat::Jsonl, ShellOutcome::Completed { exit_code, elapsed_ms, .. }) => emit_jsonl(&json!({
                        "type": "worker_done",
                        "iteration": iteration,
                        "exit_code": exit_code,
                        "elapsed_ms": elapsed_ms,
                    })),
                    (LoopFormat::Jsonl, ShellOutcome::TimedOut { elapsed_ms, .. }) => emit_jsonl(&json!({
                        "type": "worker_done",
                        "iteration": iteration,
                        "timed_out": true,
                        "elapsed_ms": elapsed_ms,
                    })),
                    (LoopFormat::Human, ShellOutcome::Completed { exit_code, stdout, stderr, .. }) => {
                        if *exit_code != 0 {
                            println!("  {}", paint(opts.color, "31", &format!("Worker exited with code {exit_code}")));
                        } else {
                            println!("  Worker completed (stdout: {} chars)", stdout.len());
                        }
                        if !stderr.trim().is_empty() {
                            let preview: String = stderr.trim().chars().take(200).collect();
                            println!("  Worker stderr: {preview}");
                        }
                    }
                    (LoopFormat::Human, ShellOutcome::TimedOut { .. }) => {
                        println!(
                            "  {}",
                            paint(opts.color, "31", &format!("Worker timed out after {}s", opts.worker_timeout_secs))
                        );
                    }
                    _ => {}
                }

                (state, ctx) = state_machine::transition(&opts.config, &state, &ctx, &LoopEvent::WorkerDone);
            }
            LoopState::Verifying { iteration } => {
                // Integrity checkpoint 2: before running verification (catches worker tampering).
                if let Err(reason) = integrity::verify(&pinned, opts.pin) {
                    (state, ctx) = state_machine::transition(&opts.config, &state, &ctx, &LoopEvent::IntegrityViolation(reason));
                    continue;
                }
                if let Some(lf) = &lock_file {
                    let violations = lock::verify_locks_for_spec(&project_root, lf, spec_path);
                    if !violations.is_empty() {
                        emit_contract_violations(opts, &violations);
                        let reason = format!("contract lock violation: {}", violations.join("; "));
                        (state, ctx) = state_machine::transition(&opts.config, &state, &ctx, &LoopEvent::IntegrityViolation(reason));
                        continue;
                    }
                }

                if opts.format == LoopFormat::Human {
                    println!("  Verifying criteria...");
                }

                let mut executions = Vec::new();

                // 1. Run compiled meta-lang Quality Gate.
                let (gate_text, gate_code) = gate::run(
                    &target_gate,
                    &GateOptions {
                        format: meta_lang::report::Format::Agent,
                        color: false,
                        strict: opts.strict,
                        static_only: opts.static_only,
                        base: opts.base.clone(),
                        allow_ruler_changes: opts.allow_ruler_changes,
                    },
                );
                let gate_outcome = if gate_code == 0 {
                    VerificationResult::Passed {
                        details: "meta-lang quality gate passed".to_string(),
                    }
                } else {
                    VerificationResult::Failed {
                        details: verifier::truncate_tail(gate_text.trim(), verifier::MAX_OUTPUT_LEN),
                    }
                };
                let mut gate_exec = CriterionExecution::from_result(
                    "GATE",
                    "gate",
                    &format!("Quality Gate ({})", target_gate.display()),
                    crate::ir::Schedule::Always,
                    gate_outcome,
                    Some(gate_code as i32),
                    None,
                );
                gate_exec.iteration = Some(iteration);
                emit_criterion(opts, &gate_exec);
                executions.push(gate_exec);

                // 2. Run schedule-filtered typed criteria (Property, Proof, Review, Human, Skip).
                for crit in &typed_criteria {
                    let mut ex = verifier::verify_criterion(crit, &opts.workdir);
                    ex.iteration = Some(iteration);
                    emit_criterion(opts, &ex);
                    executions.push(ex);
                }

                // Integrity checkpoint 3: after verification (catches verifier tampering).
                if let Err(reason) = integrity::verify(&pinned, opts.pin) {
                    (state, ctx) = state_machine::transition(&opts.config, &state, &ctx, &LoopEvent::IntegrityViolation(reason));
                    continue;
                }

                let failed: Vec<CriterionExecution> = executions.iter().filter(|e| e.outcome.is_failed()).cloned().collect();
                last_executions = executions;

                if failed.is_empty() {
                    (state, ctx) = state_machine::transition(&opts.config, &state, &ctx, &LoopEvent::AllPassed);
                    if opts.format == LoopFormat::Jsonl {
                        emit_jsonl(&json!({
                            "type": "iteration_done",
                            "iteration": iteration,
                            "passed": true,
                            "failed_count": 0,
                        }));
                    }
                } else {
                    let failure_keys: Vec<String> = failed.iter().map(|f| f.description.clone()).collect();
                    last_failures = failed;
                    (state, ctx) = state_machine::transition(&opts.config, &state, &ctx, &LoopEvent::SomeFailed(failure_keys));
                    match opts.format {
                        LoopFormat::Jsonl => emit_jsonl(&json!({
                            "type": "iteration_done",
                            "iteration": iteration,
                            "passed": false,
                            "failed_count": last_failures.len(),
                        })),
                        LoopFormat::Human if !state.is_terminal() => {
                            println!("  {} criteria failed, retrying...\n", last_failures.len());
                        }
                        _ => {}
                    }
                }
            }
            _ => break,
        }
    }

    // Emit final report.
    let passed = matches!(state, LoopState::Passed { .. });
    match opts.format {
        LoopFormat::Jsonl => emit_jsonl(&json!({
            "type": "loop_done",
            "spec": spec_name,
            "state": state.summary(),
            "passed": passed,
        })),
        LoopFormat::Json => {
            let report = json!({
                "schema": "rubicon.loop/v1",
                "spec": spec_name,
                "state": state,
                "state_summary": state.summary(),
                "passed": passed,
                "criteria": last_executions,
            });
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
        }
        LoopFormat::Agent => {
            println!("rubicon loop: {} {} — {}", if passed { "PASS" } else { "FAIL" }, spec_name, state.summary());
            for f in &last_failures {
                println!("- {}: {}", f.description, f.details);
            }
        }
        LoopFormat::Human => {
            println!();
            match &state {
                LoopState::Passed { iterations } => {
                    println!(
                        "{}",
                        paint(opts.color, "1;32", &format!("✓ All criteria passed after {iterations} iteration(s)."))
                    );
                }
                LoopState::Stuck { iterations, failing_criteria } => {
                    eprintln!(
                        "{}",
                        paint(
                            opts.color,
                            "1;31",
                            &format!(
                                "✗ Stuck after {iterations} iteration(s). Same failures for {} consecutive iterations:",
                                opts.config.stuck_threshold
                            )
                        )
                    );
                    for f in failing_criteria {
                        eprintln!("  - {f}");
                    }
                }
                LoopState::MaxIterationsReached { iterations } => {
                    eprintln!("{}", paint(opts.color, "1;31", &format!("✗ Reached maximum iterations ({iterations}).")));
                }
                LoopState::IntegrityViolation { reason } => {
                    eprintln!("{}", paint(opts.color, "1;31", &format!("✗ Integrity violation: {reason}")));
                }
                LoopState::Escalated { reason } => {
                    eprintln!("{}", paint(opts.color, "1;33", &format!("! Escalated: {reason}")));
                }
                _ => {}
            }
        }
    }

    Ok(match state {
        LoopState::Passed { .. } => 0,
        LoopState::IntegrityViolation { .. } => 2,
        _ => 1,
    })
}

fn emit_criterion(opts: &LoopOptions, ex: &CriterionExecution) {
    match opts.format {
        LoopFormat::Jsonl => emit_jsonl(&serde_json::to_value(ex).unwrap()),
        LoopFormat::Human => {
            let tag = match &ex.outcome {
                VerificationResult::Passed { .. } => paint(opts.color, "32", "PASS"),
                VerificationResult::Failed { .. } => paint(opts.color, "31", "FAIL"),
                VerificationResult::Skipped { .. } => paint(opts.color, "33", "SKIP"),
            };
            if let VerificationResult::Skipped { reason } = &ex.outcome {
                println!("    [{tag}] {} — {}", ex.description, paint(opts.color, "2", reason));
            } else {
                println!("    [{tag}] {}", ex.description);
            }
        }
        LoopFormat::Agent | LoopFormat::Json => {}
    }
}

fn emit_contract_violations(opts: &LoopOptions, violations: &[String]) {
    match opts.format {
        LoopFormat::Jsonl => {
            for v in violations {
                emit_jsonl(&json!({ "type": "contract_violation", "message": v }));
            }
        }
        LoopFormat::Human => {
            eprintln!("  {}", paint(opts.color, "1;31", "contract lock violated:"));
            for v in violations {
                eprintln!("    - {v}");
            }
        }
        LoopFormat::Agent | LoopFormat::Json => {}
    }
}

pub fn default_lock_path() -> PathBuf {
    PathBuf::from(DEFAULT_LOCK_FILE)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Theorem: buildPrompt_empty_failures — no failures returns base prompt unchanged.
    #[test]
    fn build_prompt_empty_failures_unchanged() {
        let base = "Implement checkout fee calculator.";
        assert_eq!(build_prompt(base, &[], 1), base);
    }

    /// Theorem: buildPrompt_nonempty_appends — failures extend (not replace) base prompt.
    #[test]
    fn build_prompt_appends_failures() {
        let base = "Implement checkout fee calculator.";
        let fail = CriterionExecution::from_result(
            "FEE-001",
            "gate",
            "Quality Gate (spec.meta)",
            crate::ir::Schedule::Always,
            VerificationResult::Failed {
                details: "expected 50, got 0".into(),
            },
            Some(1),
            None,
        );
        let out = build_prompt(base, &[fail], 2);
        assert!(out.starts_with(base));
        assert!(out.contains("Previous failures (iteration 2)"));
        assert!(out.contains("expected 50, got 0"));
    }
}
