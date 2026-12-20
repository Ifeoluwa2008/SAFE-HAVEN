# SOC tooling, query cache, and state-access optimisation (#1130–#1133)

## SOC threat detection (#1130)

- `configure_soc(admin, config)` / `get_soc_config()` — thresholds:
  `enabled`, `window_secs`, `max_actions_per_window`,
  `large_amount_threshold`, `auto_pause_on_critical`.
  Defaults: enabled, 3600s window, 20 actions, 100_000_000 threshold,
  auto-pause off.
- `record_soc_action(actor, kind, amount)` scores a sensitive action and
  returns a `SocAlert` when a threshold trips. Kinds: 1 = rapid actions,
  2 = large amount, 3 = emergency withdrawal. Severity 2 = high,
  3 = critical (amount >= 4x threshold, or count > 2x window limit).
- Emergency withdrawals are scored internally and emit `soc_alert` events.
- Alerts are stored in a fixed 64-slot ring: `get_soc_alert(id)`,
  `get_soc_alert_count()`, `get_recent_soc_alerts(limit)`.

## State access (#1131)

- `get_deposit` extends TTL only when it is below the bump threshold.
- Active-deposit-id removal is swap-remove.
- `get_depositor_summary(depositor)` returns active count and total amount
  in one pass over the active-id list.

## Query cache (#1132)

- `get_deposit_summary_cached(depositor, deposit_id)` returns a summary
  cached in temporary storage, valid for at most 12 ledgers.
- `invalidate_deposit_summary(depositor, deposit_id)` drops the entry
  (also done automatically on emergency withdrawal).
- `get_cache_stats()` returns hit/miss/invalidation counters.
- Use `get_vault` when a guaranteed-fresh value is required.

## WASM size (#1133)

SOC/cache code avoids `String` allocations on hot paths, uses bounded
storage, and the release profile strips fully while keeping
`opt-level = "z"`, LTO, one codegen unit, panic-abort, and overflow checks.
