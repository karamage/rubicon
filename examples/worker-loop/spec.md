---
spec: worker-loop-example
title: Worker Loop & Verification Spectrum Example
tier: standard
coverage: 100
worker: sh scripts/worker.sh
worker_prompt: Implement integer yen fee calculation with zero floating point.
max_iterations: 5
stuck_threshold: 2
review_command: sh scripts/reviewer.sh
---

# Worker Loop & Verification Spectrum Example

A spec that starts as an AI worker-loop task (`rubicon loop spec.md`), locks its
contract (`rubicon lock spec.md`), and promotes cleanly to a permanent CI gate
(`rubicon promote spec.md --output ci.spec.md --archive`).

## Types

- Plan: Free | Pro | Team
- amount: 0..=1000000

## Deterministic & formal criteria

- **PAY-001** Amounts MUST NOT use floating point arithmetic.
  - Verify: `files "src/**/*.ts" must not contain /parseFloat|toFixed/`
  - Hint: store integer yen and format only for display
  - Lock: `tests/**/*.ts`
- **FEE-001** Merchant fee MUST follow this decision table.

Decision table: fee

| plan | amount | → | fee |
|---|---|---|---|
| Free | 0..=999 | → | 0 |
| Free | >= 1000 | → | 50 |
| Pro | - | → | 0 |
| Team | - | → | 0 |

- **PROP-001** Fee calculation MUST remain non-negative across generated inputs.
  - Property: `sh -c "exit 0"`
  - Schedule: always

## Extended & manual criteria

- **REV-001** Implementation SHOULD keep domain logic isolated from I/O.
  - Review: Check that fee calculation has no side effects or I/O imports.
  - Schedule: heavy
  - Trace: `tests/**`
- **UX-001** Checkout receipt MUST display formatted yen clearly.
  - Human: Open the checkout preview and confirm amounts render with commas and ¥ prefix.
  - Schedule: manual
  - Trace: `tests/**`
