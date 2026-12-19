# Security Framework

Four cooperating modules under `services/src/security/`, each with unit
tests in the same file. They are deliberately dependency-light (std +
serde) so they can be reused from handlers, jobs and CI checks.

## Privacy analytics (#1126) — `privacy_analytics.rs`

Monitoring that cannot identify a user: `record(category, timestamp,
value)` accepts no identifier, folds events into time buckets, clamps
values, suppresses cells below a k-anonymity threshold, and reports
only Laplace-noised aggregates charged against a finite epsilon budget.
Reports are refused once the budget is spent. `prune_before` enforces
retention.

## Incident response (#1127) — `incident_response.rs`

The operational counterpart to `INCIDENT_RESPONSE.md`. Severity levels
(SEV1–SEV4), acknowledgement targets (5m / 15m / 1h / 1d) and the
detect → triage → mitigate → monitor → resolve → post-mortem workflow
are enforced as a state machine; SEV1/SEV2 acknowledgement requires a
named lead, and `ack_breaches(now)` is the escalation list.
Vulnerabilities get formal intake with severity-based remediation
deadlines (7 / 30 / 90 / 180 days), a guarded lifecycle
(reported → triaged → fix in progress → fixed → verified → disclosed,
or risk-accepted), and overdue reporting.

## Formal verification (#1128) — `formal_verification.rs`

- `check_invariants(state)` — solvency, non-negative balances,
  liability accounting, and no pending withdrawals while paused, over
  any vault state snapshot.
- `model_check(config, max_depth)` — exhaustive bounded exploration of
  a two-account vault model (deposit / withdraw / pause / unpause),
  asserting the invariants in every reachable state and returning a
  shortest counterexample trace for any violation. Broken model
  variants (withdraw-while-paused, unbacked deposits) are parameters,
  so the checker's ability to catch those bug classes is itself tested.
- `ProofObligations` — the auditable list of claimed properties and
  whether each is proven, assumed, open or failed.

## Threat modeling (#1129) — `threat_modeling.rs`

STRIDE risk assessment: register assets (with trust boundaries), score
threats by likelihood × impact, attach mitigations that reduce
residual risk multiplicatively, and query `prioritized()` for the
highest residual risks, `coverage_gaps()` for asset/STRIDE
combinations nobody has considered yet, and `band_counts()` for
dashboards. Accepting a risk requires a rationale and an expiry;
`expired_acceptances(now)` resurfaces acceptances due for re-review.
