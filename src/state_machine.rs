//! Pure-core worker-loop state machine.
//!
//! Zero IO, zero side effects. Every transition is deterministic and satisfies:
//! - **Absorbing terminal states**: once terminal, all events are ignored.
//! - **Guaranteed termination**: every retry strictly increases `iteration`
//!   (strictly decreasing fuel `max_iterations - iteration`), so the loop
//!   reaches a terminal state within `max_iterations`.
//! - **Stuck detection**: enters `Stuck` iff the exact same failing criteria
//!   repeat for `stuck_threshold` consecutive iterations.
//! - **No skipped verification**: `Passed` is only reachable from `Verifying`
//!   on `AllPassed`.
//! - **Immediate integrity abort**: `IntegrityViolation` from any non-terminal
//!   state transitions directly to terminal `IntegrityViolation` (never `Passed`).

use serde::Serialize;

/// Default maximum worker-loop iterations.
pub const DEFAULT_MAX_ITERATIONS: usize = 10;

/// Default consecutive identical failure threshold for stuck detection.
pub const DEFAULT_STUCK_THRESHOLD: usize = 3;

/// Configuration for the worker-loop controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct LoopConfig {
    pub max_iterations: usize,
    pub stuck_threshold: usize,
}

impl Default for LoopConfig {
    fn default() -> Self {
        Self {
            max_iterations: DEFAULT_MAX_ITERATIONS,
            stuck_threshold: DEFAULT_STUCK_THRESHOLD,
        }
    }
}

/// Orchestration state of the worker loop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LoopState {
    Ready,
    WorkerRunning { iteration: usize },
    Verifying { iteration: usize },
    Passed { iterations: usize },
    Stuck { iterations: usize, failing_criteria: Vec<String> },
    MaxIterationsReached { iterations: usize },
    Escalated { reason: String },
    IntegrityViolation { reason: String },
}

impl LoopState {
    /// Whether this state is terminal (absorbing).
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            LoopState::Passed { .. }
                | LoopState::Stuck { .. }
                | LoopState::MaxIterationsReached { .. }
                | LoopState::Escalated { .. }
                | LoopState::IntegrityViolation { .. }
        )
    }

    /// Lifecycle phase monotonically non-decreasing: 0 = Ready, 1 = Working, 2 = Terminal.
    pub fn phase(&self) -> u8 {
        match self {
            LoopState::Ready => 0,
            LoopState::WorkerRunning { .. } | LoopState::Verifying { .. } => 1,
            _ => 2,
        }
    }

    /// Current iteration count (0 in Ready; None for Escalated/IntegrityViolation).
    pub fn iteration(&self) -> Option<usize> {
        match self {
            LoopState::Ready => Some(0),
            LoopState::WorkerRunning { iteration } | LoopState::Verifying { iteration } => Some(*iteration),
            LoopState::Passed { iterations } | LoopState::Stuck { iterations, .. } | LoopState::MaxIterationsReached { iterations } => Some(*iterations),
            LoopState::Escalated { .. } | LoopState::IntegrityViolation { .. } => None,
        }
    }

    /// Human/machine-readable state summary.
    pub fn summary(&self) -> String {
        match self {
            LoopState::Ready => "ready".to_string(),
            LoopState::WorkerRunning { iteration } => format!("worker_running (iteration {iteration})"),
            LoopState::Verifying { iteration } => format!("verifying (iteration {iteration})"),
            LoopState::Passed { iterations } => format!("passed after {iterations} iteration(s)"),
            LoopState::Stuck { iterations, .. } => format!("stuck after {iterations} iteration(s)"),
            LoopState::MaxIterationsReached { iterations } => format!("max iterations reached ({iterations})"),
            LoopState::Escalated { reason } => format!("escalated: {reason}"),
            LoopState::IntegrityViolation { reason } => format!("integrity violation: {reason}"),
        }
    }
}

/// Events driving the pure transition function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoopEvent {
    Start,
    WorkerDone,
    AllPassed,
    SomeFailed(Vec<String>),
    IntegrityViolation(String),
}

/// Internal context tracking consecutive identical failures for stuck detection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoopContext {
    pub consecutive_failure_count: usize,
    pub previous_failures: Vec<String>,
}

impl LoopContext {
    pub fn initial() -> Self {
        Self::default()
    }
}

/// Compute the updated consecutive failure count.
/// Increments when `failures` matches `ctx.previous_failures`, otherwise resets to 1.
pub fn new_failure_count(ctx: &LoopContext, failures: &[String]) -> usize {
    if failures == ctx.previous_failures.as_slice() {
        ctx.consecutive_failure_count + 1
    } else {
        1
    }
}

/// Pure, total, deterministic state transition function.
pub fn transition(config: &LoopConfig, state: &LoopState, ctx: &LoopContext, event: &LoopEvent) -> (LoopState, LoopContext) {
    // Terminal states are absorbing — ignore all events.
    if state.is_terminal() {
        return (state.clone(), ctx.clone());
    }

    match (state, event) {
        // Integrity violation from any non-terminal state immediately aborts.
        (_, LoopEvent::IntegrityViolation(reason)) => (LoopState::IntegrityViolation { reason: reason.clone() }, ctx.clone()),

        // Ready → WorkerRunning(1) on any non-violation event.
        (LoopState::Ready, _) => (LoopState::WorkerRunning { iteration: 1 }, ctx.clone()),

        // WorkerRunning → Verifying on WorkerDone; ignore other non-violation events.
        (LoopState::WorkerRunning { iteration }, LoopEvent::WorkerDone) => (LoopState::Verifying { iteration: *iteration }, ctx.clone()),
        (LoopState::WorkerRunning { iteration }, _) => (LoopState::WorkerRunning { iteration: *iteration }, ctx.clone()),

        // Verifying + AllPassed → Passed.
        (LoopState::Verifying { iteration }, LoopEvent::AllPassed) => (LoopState::Passed { iterations: *iteration }, ctx.clone()),

        // Verifying + SomeFailed → MaxIterationsReached | Stuck | WorkerRunning(iteration + 1).
        (LoopState::Verifying { iteration }, LoopEvent::SomeFailed(failures)) => {
            if *iteration >= config.max_iterations {
                (LoopState::MaxIterationsReached { iterations: *iteration }, ctx.clone())
            } else {
                let count = new_failure_count(ctx, failures);
                let next_ctx = LoopContext {
                    consecutive_failure_count: count,
                    previous_failures: failures.clone(),
                };
                if count >= config.stuck_threshold {
                    (
                        LoopState::Stuck {
                            iterations: *iteration,
                            failing_criteria: failures.clone(),
                        },
                        next_ctx,
                    )
                } else {
                    (LoopState::WorkerRunning { iteration: iteration + 1 }, next_ctx)
                }
            }
        }

        // Verifying: Start / WorkerDone are no-ops.
        (LoopState::Verifying { iteration }, LoopEvent::Start | LoopEvent::WorkerDone) => (LoopState::Verifying { iteration: *iteration }, ctx.clone()),

        // Unreachable because terminal states returned early above.
        (terminal, _) => (terminal.clone(), ctx.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_events() -> Vec<LoopEvent> {
        vec![
            LoopEvent::Start,
            LoopEvent::WorkerDone,
            LoopEvent::AllPassed,
            LoopEvent::SomeFailed(vec!["A-001".into()]),
            LoopEvent::SomeFailed(vec!["B-002".into()]),
            LoopEvent::IntegrityViolation("tampered".into()),
        ]
    }

    fn all_terminal_states() -> Vec<LoopState> {
        vec![
            LoopState::Passed { iterations: 1 },
            LoopState::Stuck {
                iterations: 3,
                failing_criteria: vec!["A-001".into()],
            },
            LoopState::MaxIterationsReached { iterations: 10 },
            LoopState::Escalated { reason: "human".into() },
            LoopState::IntegrityViolation { reason: "hash".into() },
        ]
    }

    /// Theorem: terminal_absorbing — terminal states ignore every event.
    #[test]
    fn terminal_states_are_absorbing() {
        let cfg = LoopConfig::default();
        let ctx = LoopContext {
            consecutive_failure_count: 2,
            previous_failures: vec!["X".into()],
        };
        for st in all_terminal_states() {
            assert!(st.is_terminal());
            for ev in all_events() {
                let (ns, nc) = transition(&cfg, &st, &ctx, &ev);
                assert_eq!(ns, st);
                assert_eq!(nc, ctx);
            }
        }
    }

    /// Theorem: no_skip_verification — Passed is only reachable from Verifying + AllPassed.
    #[test]
    fn no_skip_verification() {
        let cfg = LoopConfig {
            max_iterations: 5,
            stuck_threshold: 3,
        };
        let ctx = LoopContext::initial();
        let non_verifying = [LoopState::Ready, LoopState::WorkerRunning { iteration: 1 }];
        for st in &non_verifying {
            for ev in all_events() {
                let (ns, _) = transition(&cfg, st, &ctx, &ev);
                assert!(!matches!(ns, LoopState::Passed { .. }), "reached Passed from {st:?} via {ev:?}");
            }
        }
        let (ns, _) = transition(&cfg, &LoopState::Verifying { iteration: 2 }, &ctx, &LoopEvent::AllPassed);
        assert_eq!(ns, LoopState::Passed { iterations: 2 });
    }

    /// Theorem: ready_unreachable & ready_always_advances.
    #[test]
    fn ready_always_advances_and_is_unreachable() {
        let cfg = LoopConfig::default();
        let ctx = LoopContext::initial();
        for ev in all_events() {
            let (ns, _) = transition(&cfg, &LoopState::Ready, &ctx, &ev);
            assert_ne!(ns, LoopState::Ready);
            assert!(matches!(ns, LoopState::WorkerRunning { iteration: 1 } | LoopState::IntegrityViolation { .. }));
        }
        let states = [
            LoopState::Ready,
            LoopState::WorkerRunning { iteration: 1 },
            LoopState::Verifying { iteration: 1 },
        ];
        for st in &states {
            for ev in all_events() {
                let (ns, _) = transition(&cfg, st, &ctx, &ev);
                assert_ne!(ns, LoopState::Ready);
            }
        }
    }

    /// Theorem: integrity_violation_terminal & integrity_violation_not_passed.
    #[test]
    fn integrity_violation_always_terminates_without_passing() {
        let cfg = LoopConfig::default();
        let ctx = LoopContext::initial();
        let non_terminals = [
            LoopState::Ready,
            LoopState::WorkerRunning { iteration: 1 },
            LoopState::Verifying { iteration: 2 },
        ];
        for st in &non_terminals {
            let (ns, _) = transition(&cfg, st, &ctx, &LoopEvent::IntegrityViolation("modified".into()));
            assert!(ns.is_terminal());
            assert!(matches!(ns, LoopState::IntegrityViolation { .. }));
            assert!(!matches!(ns, LoopState::Passed { .. }));
        }
    }

    /// Theorem: stuck_iff_threshold — fires iff same failures repeat stuck_threshold times,
    /// and resets to 1 when failures change.
    #[test]
    fn stuck_detection_threshold_and_reset() {
        let cfg = LoopConfig {
            max_iterations: 10,
            stuck_threshold: 3,
        };
        let mut st = LoopState::Ready;
        let mut ctx = LoopContext::initial();
        (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::Start);

        // Iter 1: fails with [A] -> count 1, retries
        (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::WorkerDone);
        (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::SomeFailed(vec!["A".into()]));
        assert_eq!(st, LoopState::WorkerRunning { iteration: 2 });
        assert_eq!(ctx.consecutive_failure_count, 1);

        // Iter 2: fails with [A] -> count 2, retries
        (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::WorkerDone);
        (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::SomeFailed(vec!["A".into()]));
        assert_eq!(st, LoopState::WorkerRunning { iteration: 3 });
        assert_eq!(ctx.consecutive_failure_count, 2);

        // Iter 3: fails with [B] (different!) -> resets count to 1, retries
        (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::WorkerDone);
        (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::SomeFailed(vec!["B".into()]));
        assert_eq!(st, LoopState::WorkerRunning { iteration: 4 });
        assert_eq!(ctx.consecutive_failure_count, 1);

        // Iter 4: fails with [B] -> count 2
        (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::WorkerDone);
        (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::SomeFailed(vec!["B".into()]));
        assert_eq!(st, LoopState::WorkerRunning { iteration: 5 });

        // Iter 5: fails with [B] -> count 3 == stuck_threshold -> Stuck!
        (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::WorkerDone);
        (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::SomeFailed(vec!["B".into()]));
        assert_eq!(ctx.consecutive_failure_count, 3);
        assert_eq!(
            st,
            LoopState::Stuck {
                iterations: 5,
                failing_criteria: vec!["B".into()],
            }
        );
    }

    /// Theorem: loop_terminates, fuel_decreases_on_retry, iteration_monotonic, phase_monotonic.
    #[test]
    fn termination_monotonicity_and_bounded_iterations() {
        for max_iterations in 1..=5 {
            let cfg = LoopConfig {
                max_iterations,
                stuck_threshold: max_iterations + 5, // disable stuck to test max_iterations bound
            };
            let mut st = LoopState::Ready;
            let mut ctx = LoopContext::initial();
            let mut steps = 0;
            (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::Start);
            while !st.is_terminal() {
                let prev_phase = st.phase();
                let prev_iter = st.iteration().unwrap();
                (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::WorkerDone);
                assert!(st.phase() >= prev_phase);
                assert_eq!(st.iteration().unwrap(), prev_iter);

                let failure = vec![format!("fail-{steps}")];
                (st, ctx) = transition(&cfg, &st, &ctx, &LoopEvent::SomeFailed(failure));
                assert!(st.phase() >= prev_phase);
                if let Some(it) = st.iteration() {
                    assert!(it >= prev_iter);
                    assert!(it <= max_iterations);
                }
                steps += 1;
                assert!(steps <= max_iterations, "failed to terminate within max_iterations");
            }
            assert_eq!(st, LoopState::MaxIterationsReached { iterations: max_iterations });
        }
    }
}
