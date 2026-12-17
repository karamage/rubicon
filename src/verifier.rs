//! Full verification spectrum executor with schedule filtering, timeouts,
//! Lean 4 proof checking (with transitive `sorry` detection), external agent
//! review verdict parsing, interactive human sign-off, and explicit skips.

use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::ir::{Requirement, Schedule, Spec};
use crate::lock::{module_to_path, target_to_module};

pub const DEFAULT_PROPERTY_TIMEOUT_SECS: u64 = 600;
pub const DEFAULT_PROOF_TIMEOUT_SECS: u64 = 300;
pub const DEFAULT_REVIEW_TIMEOUT_SECS: u64 = 600;
pub const MAX_OUTPUT_LEN: usize = 2000;

pub const REVIEW_PROMPT_ENV: &str = "RUBICON_REVIEW_PROMPT";
pub const REVIEW_SYSTEM_PROMPT_ENV: &str = "RUBICON_REVIEW_SYSTEM_PROMPT";

pub const REVIEW_SYSTEM_PROMPT: &str = "You are an independent reviewer verifying a specification requirement. \
Review the codebase according to the prompt below. \
You MUST end your response with a JSON block on its own line:\n\
```json\n{\"pass\": true}\n```\n\
or\n\
```json\n{\"pass\": false, \"reason\": \"explanation\"}\n```\n\
Write your analysis before the JSON block. The JSON block must be the last thing in your response.";

/// Execution context for schedule filtering (`Full ⊃ Extended ⊃ Auto`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunContext {
    /// Only `always` criteria run (default when `CI=true` or `--auto`).
    Auto,
    /// `always` + `heavy` criteria run (`--extended`).
    Extended,
    /// All criteria run, including `manual` interactive checks (`--full` or local default).
    Full,
}

impl RunContext {
    /// Resolve context: explicit flag > `CI=true` → Auto > Full.
    pub fn resolve(explicit: Option<RunContext>) -> Self {
        match explicit {
            Some(c) => c,
            None => {
                if std::env::var("CI").ok().as_deref() == Some("true") {
                    RunContext::Auto
                } else {
                    RunContext::Full
                }
            }
        }
    }

    pub fn allows(self, schedule: Schedule) -> bool {
        match self {
            RunContext::Full => true,
            RunContext::Extended => schedule != Schedule::Manual,
            RunContext::Auto => schedule == Schedule::Always,
        }
    }
}

/// Outcome of verifying a single criterion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum VerificationResult {
    Passed { details: String },
    Failed { details: String },
    Skipped { reason: String },
}

impl VerificationResult {
    pub fn is_passed(&self) -> bool {
        matches!(self, VerificationResult::Passed { .. })
    }
    pub fn is_failed(&self) -> bool {
        matches!(self, VerificationResult::Failed { .. })
    }
    pub fn is_skipped(&self) -> bool {
        matches!(self, VerificationResult::Skipped { .. })
    }
    pub fn status_str(&self) -> &'static str {
        match self {
            VerificationResult::Passed { .. } => "passed",
            VerificationResult::Failed { .. } => "failed",
            VerificationResult::Skipped { .. } => "skipped",
        }
    }
    pub fn details_str(&self) -> &str {
        match self {
            VerificationResult::Passed { details } | VerificationResult::Failed { details } => details,
            VerificationResult::Skipped { reason } => reason,
        }
    }
}

/// A typed executable criterion extracted from a spec requirement.
#[derive(Clone, Debug)]
pub struct TypedCriterion {
    pub req_id: String,
    pub description: String,
    pub schedule: Schedule,
    pub skip: Option<String>,
    pub kind: CriterionKind,
}

#[derive(Clone, Debug)]
pub enum CriterionKind {
    Property {
        command: String,
        timeout_secs: u64,
    },
    Proof {
        prover: String,
        target: String,
    },
    Review {
        prompt: String,
        command: Option<String>,
        timeout_secs: u64,
    },
    Human {
        instruction: String,
    },
}

impl CriterionKind {
    pub fn label(&self) -> &'static str {
        match self {
            CriterionKind::Property { .. } => "property",
            CriterionKind::Proof { .. } => "proof",
            CriterionKind::Review { .. } => "review",
            CriterionKind::Human { .. } => "human",
        }
    }

    pub fn default_schedule(&self) -> Schedule {
        match self {
            CriterionKind::Human { .. } => Schedule::Manual,
            CriterionKind::Review { .. } => Schedule::Heavy,
            CriterionKind::Property { .. } | CriterionKind::Proof { .. } => Schedule::Always,
        }
    }
}

/// Single criterion execution result + metadata (used in JSON & JSONL).
#[derive(Clone, Debug, Serialize)]
pub struct CriterionExecution {
    #[serde(rename = "type")]
    pub event_type: &'static str,
    pub requirement: String,
    pub kind: String,
    pub description: String,
    pub schedule: Schedule,
    pub result: &'static str,
    pub details: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iteration: Option<usize>,
    #[serde(skip)]
    pub outcome: VerificationResult,
}

impl CriterionExecution {
    pub fn from_result(
        req_id: &str,
        kind: &str,
        description: &str,
        schedule: Schedule,
        outcome: VerificationResult,
        exit_code: Option<i32>,
        elapsed_ms: Option<u64>,
    ) -> Self {
        Self {
            event_type: "criterion",
            requirement: req_id.to_string(),
            kind: kind.to_string(),
            description: description.to_string(),
            schedule,
            result: outcome.status_str(),
            details: outcome.details_str().to_string(),
            exit_code,
            elapsed_ms,
            iteration: None,
            outcome,
        }
    }
}

/// Extract all typed (non-meta-lang) criteria from a `Spec`.
pub fn collect_criteria(spec: &Spec) -> Vec<TypedCriterion> {
    let mut out = Vec::new();
    for r in &spec.requirements {
        collect_req_criteria(r, spec.meta.review_command.as_deref(), &mut out);
    }
    out
}

fn collect_req_criteria(r: &Requirement, default_review_cmd: Option<&str>, out: &mut Vec<TypedCriterion>) {
    let base_desc = r.title.as_deref().unwrap_or(&r.text);
    for p in &r.properties {
        let kind = CriterionKind::Property {
            command: p.command.clone(),
            timeout_secs: p.timeout_secs.unwrap_or(DEFAULT_PROPERTY_TIMEOUT_SECS),
        };
        let schedule = r.schedule.unwrap_or_else(|| kind.default_schedule());
        out.push(TypedCriterion {
            req_id: r.id.clone(),
            description: format!("{} [property] {}", r.id, base_desc),
            schedule,
            skip: r.skip.clone(),
            kind,
        });
    }
    for pr in &r.proofs {
        let kind = CriterionKind::Proof {
            prover: pr.prover.clone(),
            target: pr.target.clone(),
        };
        let schedule = r.schedule.unwrap_or_else(|| kind.default_schedule());
        out.push(TypedCriterion {
            req_id: r.id.clone(),
            description: format!("{} [proof] {}", r.id, pr.target),
            schedule,
            skip: r.skip.clone(),
            kind,
        });
    }
    for rv in &r.reviews {
        let kind = CriterionKind::Review {
            prompt: rv.prompt.clone(),
            command: rv.command.clone().or_else(|| default_review_cmd.map(str::to_string)),
            timeout_secs: rv.timeout_secs.unwrap_or(DEFAULT_REVIEW_TIMEOUT_SECS),
        };
        let schedule = r.schedule.unwrap_or_else(|| kind.default_schedule());
        out.push(TypedCriterion {
            req_id: r.id.clone(),
            description: format!("{} [review] {}", r.id, base_desc),
            schedule,
            skip: r.skip.clone(),
            kind,
        });
    }
    for h in &r.humans {
        let kind = CriterionKind::Human {
            instruction: h.instruction.clone(),
        };
        let schedule = r.schedule.unwrap_or_else(|| kind.default_schedule());
        out.push(TypedCriterion {
            req_id: r.id.clone(),
            description: format!("{} [human] {}", r.id, base_desc),
            schedule,
            skip: r.skip.clone(),
            kind,
        });
    }
}

/// Filter criteria by `RunContext`.
pub fn filter_by_schedule(criteria: &[TypedCriterion], ctx: RunContext) -> Vec<TypedCriterion> {
    criteria.iter().filter(|c| ctx.allows(c.schedule)).cloned().collect()
}

/// Output of a shell command run with timeout enforcement.
#[derive(Clone, Debug)]
pub enum ShellOutcome {
    Completed {
        exit_code: i32,
        stdout: String,
        stderr: String,
        elapsed_ms: u64,
    },
    TimedOut {
        stdout: String,
        stderr: String,
        elapsed_ms: u64,
    },
}

/// Keep the tail (most recent characters) of output up to `max_len`.
pub fn truncate_tail(s: &str, max_len: usize) -> String {
    let count = s.chars().count();
    if count <= max_len {
        s.to_string()
    } else {
        let tail: String = s.chars().skip(count - max_len).collect();
        format!("...(truncated)\n{tail}")
    }
}

fn format_output(stdout: &str, stderr: &str) -> String {
    let out = stdout.trim();
    let err = stderr.trim();
    let combined = if err.is_empty() {
        out.to_string()
    } else if out.is_empty() {
        format!("STDERR:\n{err}")
    } else {
        format!("{out}\nSTDERR:\n{err}")
    };
    truncate_tail(&combined, MAX_OUTPUT_LEN)
}

/// Execute a shell command with timeout, optional working directory, and env vars.
pub fn run_shell_with_timeout(command: &str, timeout_secs: u64, workdir: Option<&Path>, envs: &[(&str, &str)]) -> Result<ShellOutcome, String> {
    let start = Instant::now();
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    };
    if let Some(dir) = workdir {
        cmd.current_dir(dir);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| format!("failed to spawn `{command}`: {e}"))?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let out_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = stdout_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    let err_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = stderr_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    });

    let deadline = Duration::from_secs(timeout_secs.max(1));
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("wait failed: {e}")),
        }
    };

    let elapsed_ms = start.elapsed().as_millis() as u64;
    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();

    if timed_out {
        Ok(ShellOutcome::TimedOut { stdout, stderr, elapsed_ms })
    } else {
        let exit_code = status.and_then(|s| s.code()).unwrap_or(1);
        Ok(ShellOutcome::Completed {
            exit_code,
            stdout,
            stderr,
            elapsed_ms,
        })
    }
}

/// Whether `name` is a shell-safe Lean module name (dot-separated ASCII identifier segments).
pub fn is_valid_module_name(name: &str) -> bool {
    let parts: Vec<&str> = name.split('.').collect();
    !parts.is_empty()
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\''))
}

/// Detect standalone `sorry` with word boundaries.
pub fn contains_sorry(source: &str) -> bool {
    let bytes = source.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'';
    let mut start = 0;
    while let Some(pos) = source[start..].find("sorry") {
        let abs = start + pos;
        let before_ok = abs == 0 || !is_ident(bytes[abs - 1]);
        let after = abs + 5;
        let after_ok = after >= bytes.len() || !is_ident(bytes[after]);
        if before_ok && after_ok {
            return true;
        }
        start = abs + 5;
    }
    false
}

/// Parse a structured JSON verdict (`{"pass": true/false}`) from an external reviewer's response.
/// Searches the last ```` ```json ```` fenced block first, then falls back to the last JSON-like
/// line containing `"pass"`.
pub fn parse_review_verdict(response: &str) -> Result<(bool, Option<String>), String> {
    let parts: Vec<&str> = response.split("```json").collect();
    let candidate = if parts.len() >= 2 {
        let last = parts.last().copied().unwrap_or("");
        last.split("```").next().unwrap_or("").trim().to_string()
    } else {
        response
            .lines()
            .rev()
            .find(|l| l.contains("\"pass\"") && (l.contains("true") || l.contains("false")))
            .map(|l| l.trim().to_string())
            .ok_or_else(|| "no verdict found in reviewer response (expected ```json block with {\"pass\": true/false})".to_string())?
    };

    let val: serde_json::Value = serde_json::from_str(&candidate).map_err(|e| format!("invalid JSON in reviewer verdict: {e}"))?;
    let pass = val
        .get("pass")
        .and_then(|v| v.as_bool())
        .ok_or_else(|| "verdict JSON missing boolean `pass` field".to_string())?;
    let reason = val.get("reason").and_then(|v| v.as_str()).map(str::to_string);
    Ok((pass, reason))
}

/// Verify a single `TypedCriterion` relative to `workdir`.
pub fn verify_criterion(c: &TypedCriterion, workdir: &Path) -> CriterionExecution {
    if let Some(reason) = &c.skip {
        return CriterionExecution::from_result(
            &c.req_id,
            c.kind.label(),
            &c.description,
            c.schedule,
            VerificationResult::Skipped { reason: reason.clone() },
            None,
            None,
        );
    }

    match &c.kind {
        CriterionKind::Property { command, timeout_secs } => verify_command(c, command, *timeout_secs, workdir, &[]),
        CriterionKind::Proof { prover, target } => verify_proof(c, prover, target, workdir),
        CriterionKind::Review { prompt, command, timeout_secs } => verify_review(c, prompt, command.as_deref(), *timeout_secs, workdir),
        CriterionKind::Human { instruction } => verify_human(c, instruction),
    }
}

fn verify_command(c: &TypedCriterion, command: &str, timeout_secs: u64, workdir: &Path, envs: &[(&str, &str)]) -> CriterionExecution {
    match run_shell_with_timeout(command, timeout_secs, Some(workdir), envs) {
        Err(e) => CriterionExecution::from_result(
            &c.req_id,
            c.kind.label(),
            &c.description,
            c.schedule,
            VerificationResult::Failed { details: e },
            None,
            None,
        ),
        Ok(ShellOutcome::TimedOut { stdout, stderr, elapsed_ms }) => CriterionExecution::from_result(
            &c.req_id,
            c.kind.label(),
            &c.description,
            c.schedule,
            VerificationResult::Failed {
                details: format!("timed out after {timeout_secs}s\n{}", format_output(&stdout, &stderr)),
            },
            None,
            Some(elapsed_ms),
        ),
        Ok(ShellOutcome::Completed {
            exit_code,
            stdout,
            stderr,
            elapsed_ms,
        }) => {
            let details = format_output(&stdout, &stderr);
            let outcome = if exit_code == 0 {
                VerificationResult::Passed { details }
            } else {
                VerificationResult::Failed {
                    details: format!("exit code {exit_code}\n{details}"),
                }
            };
            CriterionExecution::from_result(
                &c.req_id,
                c.kind.label(),
                &c.description,
                c.schedule,
                outcome,
                Some(exit_code),
                Some(elapsed_ms),
            )
        }
    }
}

fn verify_proof(c: &TypedCriterion, prover: &str, target: &str, workdir: &Path) -> CriterionExecution {
    if prover != "lean4" {
        return CriterionExecution::from_result(
            &c.req_id,
            "proof",
            &c.description,
            c.schedule,
            VerificationResult::Failed {
                details: format!("unsupported prover `{prover}` (supported: lean4)"),
            },
            None,
            None,
        );
    }
    let Some(module) = target_to_module(target) else {
        return CriterionExecution::from_result(
            &c.req_id,
            "proof",
            &c.description,
            c.schedule,
            VerificationResult::Failed {
                details: format!("invalid target `{target}` (expected Module.theorem)"),
            },
            None,
            None,
        );
    };
    if !is_valid_module_name(&module) {
        return CriterionExecution::from_result(
            &c.req_id,
            "proof",
            &c.description,
            c.schedule,
            VerificationResult::Failed {
                details: format!("invalid module name `{module}`"),
            },
            None,
            None,
        );
    }
    let rel_path = module_to_path(&module);
    if !workdir.join(&rel_path).exists() {
        return CriterionExecution::from_result(
            &c.req_id,
            "proof",
            &c.description,
            c.schedule,
            VerificationResult::Failed {
                details: format!("proof source file not found: {rel_path}"),
            },
            None,
            None,
        );
    }
    let cmd = format!("lake build {module}");
    match run_shell_with_timeout(&cmd, DEFAULT_PROOF_TIMEOUT_SECS, Some(workdir), &[]) {
        Err(e) => CriterionExecution::from_result(
            &c.req_id,
            "proof",
            &c.description,
            c.schedule,
            VerificationResult::Failed { details: e },
            None,
            None,
        ),
        Ok(ShellOutcome::TimedOut { stdout, stderr, elapsed_ms }) => CriterionExecution::from_result(
            &c.req_id,
            "proof",
            &c.description,
            c.schedule,
            VerificationResult::Failed {
                details: format!("proof build timed out after {DEFAULT_PROOF_TIMEOUT_SECS}s\n{}", format_output(&stdout, &stderr)),
            },
            None,
            Some(elapsed_ms),
        ),
        Ok(ShellOutcome::Completed {
            exit_code,
            stdout,
            stderr,
            elapsed_ms,
        }) => {
            if exit_code != 0 {
                return CriterionExecution::from_result(
                    &c.req_id,
                    "proof",
                    &c.description,
                    c.schedule,
                    VerificationResult::Failed {
                        details: format!("proof build failed (exit code {exit_code})\n{}", format_output(&stdout, &stderr)),
                    },
                    Some(exit_code),
                    Some(elapsed_ms),
                );
            }
            if stderr.contains("uses 'sorry'") || stdout.contains("uses 'sorry'") {
                return CriterionExecution::from_result(
                    &c.req_id,
                    "proof",
                    &c.description,
                    c.schedule,
                    VerificationResult::Failed {
                        details: format!("sorry detected in dependency graph\n{}", format_output(&stdout, &stderr)),
                    },
                    Some(exit_code),
                    Some(elapsed_ms),
                );
            }
            CriterionExecution::from_result(
                &c.req_id,
                "proof",
                &c.description,
                c.schedule,
                VerificationResult::Passed {
                    details: format!("theorem {target} verified (module {module} builds, no sorry)"),
                },
                Some(exit_code),
                Some(elapsed_ms),
            )
        }
    }
}

fn verify_review(c: &TypedCriterion, prompt: &str, command: Option<&str>, timeout_secs: u64, workdir: &Path) -> CriterionExecution {
    let Some(cmd) = command else {
        return CriterionExecution::from_result(
            &c.req_id,
            "review",
            &c.description,
            c.schedule,
            VerificationResult::Failed {
                details: "no reviewer command configured (set `review_command:` in front matter or `` - Review: `<cmd>` <prompt> ``)".to_string(),
            },
            None,
            None,
        );
    };
    let envs = [(REVIEW_PROMPT_ENV, prompt), (REVIEW_SYSTEM_PROMPT_ENV, REVIEW_SYSTEM_PROMPT)];
    match run_shell_with_timeout(cmd, timeout_secs, Some(workdir), &envs) {
        Err(e) => CriterionExecution::from_result(
            &c.req_id,
            "review",
            &c.description,
            c.schedule,
            VerificationResult::Failed { details: e },
            None,
            None,
        ),
        Ok(ShellOutcome::TimedOut { stdout, stderr, elapsed_ms }) => CriterionExecution::from_result(
            &c.req_id,
            "review",
            &c.description,
            c.schedule,
            VerificationResult::Failed {
                details: format!("reviewer timed out after {timeout_secs}s\n{}", format_output(&stdout, &stderr)),
            },
            None,
            Some(elapsed_ms),
        ),
        Ok(ShellOutcome::Completed {
            exit_code,
            stdout,
            stderr,
            elapsed_ms,
        }) => {
            if exit_code != 0 {
                return CriterionExecution::from_result(
                    &c.req_id,
                    "review",
                    &c.description,
                    c.schedule,
                    VerificationResult::Failed {
                        details: format!("reviewer exited with code {exit_code}\n{}", truncate_tail(stderr.trim(), MAX_OUTPUT_LEN)),
                    },
                    Some(exit_code),
                    Some(elapsed_ms),
                );
            }
            let outcome = match parse_review_verdict(&stdout) {
                Ok((true, _)) => VerificationResult::Passed {
                    details: truncate_tail(stdout.trim(), MAX_OUTPUT_LEN),
                },
                Ok((false, Some(reason))) => VerificationResult::Failed { details: reason },
                Ok((false, None)) => VerificationResult::Failed {
                    details: truncate_tail(stdout.trim(), MAX_OUTPUT_LEN),
                },
                Err(e) => VerificationResult::Failed {
                    details: format!("could not parse reviewer verdict: {e}\n{}", truncate_tail(stdout.trim(), MAX_OUTPUT_LEN)),
                },
            };
            CriterionExecution::from_result(&c.req_id, "review", &c.description, c.schedule, outcome, Some(exit_code), Some(elapsed_ms))
        }
    }
}

fn verify_human(c: &TypedCriterion, instruction: &str) -> CriterionExecution {
    let mut stderr = io::stderr();
    let _ = writeln!(stderr, "    → {}", c.description);
    for line in instruction.lines() {
        let t = line.trim();
        if !t.is_empty() {
            let _ = writeln!(stderr, "      {t}");
        }
    }
    let stdin = io::stdin();
    let mut handle = stdin.lock();
    let outcome = prompt_human_from(&mut handle, &mut stderr);
    CriterionExecution::from_result(&c.req_id, "human", &c.description, c.schedule, outcome, None, None)
}

/// Interactive `[y/n]` sign-off loop. Fails loudly on EOF/empty (non-interactive context)
/// — never silently skips verification!
pub fn prompt_human_from<R: BufRead, W: Write>(reader: &mut R, writer: &mut W) -> VerificationResult {
    let _ = write!(writer, "    Accept? [y/n]: ");
    let _ = writer.flush();
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => {
                return VerificationResult::Failed {
                    details: "non-interactive context (stdin unavailable)".to_string(),
                };
            }
            Ok(_) => {
                let ans = line.trim().to_lowercase();
                match ans.as_str() {
                    "y" | "yes" => {
                        return VerificationResult::Passed {
                            details: "accepted by human".to_string(),
                        };
                    }
                    "n" | "no" => {
                        return VerificationResult::Failed {
                            details: "rejected by human".to_string(),
                        };
                    }
                    "" => {
                        return VerificationResult::Failed {
                            details: "non-interactive context".to_string(),
                        };
                    }
                    _ => {
                        let _ = write!(writer, "    Invalid input. Accept? [y/n]: ");
                        let _ = writer.flush();
                    }
                }
            }
        }
    }
}

/// Whether all executions passed (no failures; skips do not fail).
pub fn all_passed(executions: &[CriterionExecution]) -> bool {
    executions.iter().all(|e| !e.outcome.is_failed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdict_parser_extracts_fenced_and_fallback_json() {
        let fenced = "Looks clean.\n```json\n{\"pass\": true}\n```\n";
        assert_eq!(parse_review_verdict(fenced).unwrap(), (true, None));

        let failed = "Found bug.\n```json\n{\"pass\": false, \"reason\": \"missing edge case\"}\n```";
        assert_eq!(parse_review_verdict(failed).unwrap(), (false, Some("missing edge case".to_string())));

        let fallback = "Analysis done.\n{\"pass\": true}\n";
        assert_eq!(parse_review_verdict(fallback).unwrap(), (true, None));

        assert!(parse_review_verdict("No verdict here").is_err());
    }

    #[test]
    fn sorry_detector_respects_word_boundaries() {
        assert!(contains_sorry("theorem x : True := by sorry"));
        assert!(contains_sorry("  sorry\n"));
        assert!(!contains_sorry("def sorryHandler := 1"));
        assert!(!contains_sorry("def my_sorry := 2"));
    }

    #[test]
    fn human_prompt_accepts_rejects_and_fails_noninteractive() {
        let mut out = Vec::new();
        let mut r = io::Cursor::new(b"maybe\ny\n");
        assert!(prompt_human_from(&mut r, &mut out).is_passed());

        let mut r = io::Cursor::new(b"no\n");
        assert!(prompt_human_from(&mut r, &mut out).is_failed());

        let mut r = io::Cursor::new(b"");
        let res = prompt_human_from(&mut r, &mut out);
        assert!(res.is_failed());
        assert!(res.details_str().contains("non-interactive"));
    }

    #[test]
    fn schedule_filtering_hierarchy() {
        assert!(RunContext::Auto.allows(Schedule::Always));
        assert!(!RunContext::Auto.allows(Schedule::Heavy));
        assert!(!RunContext::Auto.allows(Schedule::Manual));

        assert!(RunContext::Extended.allows(Schedule::Always));
        assert!(RunContext::Extended.allows(Schedule::Heavy));
        assert!(!RunContext::Extended.allows(Schedule::Manual));

        assert!(RunContext::Full.allows(Schedule::Always));
        assert!(RunContext::Full.allows(Schedule::Heavy));
        assert!(RunContext::Full.allows(Schedule::Manual));
    }
}
