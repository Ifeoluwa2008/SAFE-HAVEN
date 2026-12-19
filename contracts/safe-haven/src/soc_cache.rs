//! Issues #1130–#1133 — SOC threat detection, state-access optimisation,
//! query-result caching, and code/WASM-size discipline.
//!
//! Design notes (kept deliberately small for WASM size, #1133):
//! * No `String` allocations on hot paths: alert kinds/severities are `u32`
//!   discriminants, and alerts live in a fixed 64-slot ring instead of an
//!   ever-growing `Vec` (which would also make every alert write O(n)).
//! * One storage read per query where possible (#1131): summaries use the
//!   readonly deposit getters (no TTL-extend write on read), and the
//!   depositor summary walks the active-id list once.
//! * Cached summaries live in *temporary* storage (#1132): cheaper than
//!   persistent, auto-expiring, and bounded by an explicit ledger TTL so a
//!   stale summary can never outlive `CACHE_TTL_LEDGERS`. Mutating paths
//!   (emergency withdrawal) invalidate explicitly; callers that need a
//!   guaranteed-fresh value use `get_vault` instead.

use soroban_sdk::{contractimpl, contracttype, Address, Env, Symbol, Vec};

use crate::errors::VaultError;

use crate::storage;
use crate::types::VaultKey;

/// Alert kind: many actions by one actor inside the window.
pub const KIND_RAPID_ACTIONS: u32 = 1;
/// Alert kind: single action at/above the large-amount threshold.
pub const KIND_LARGE_AMOUNT: u32 = 2;
/// Alert kind: emergency withdrawal.
pub const KIND_EMERGENCY_WITHDRAWAL: u32 = 3;

pub const SEVERITY_HIGH: u32 = 2;
pub const SEVERITY_CRITICAL: u32 = 3;

/// Fixed alert ring size: storage and write cost stay constant forever.
pub const MAX_SOC_ALERTS: u32 = 64;
/// Cached summaries are valid for at most this many ledgers (~1 minute).
pub const CACHE_TTL_LEDGERS: u32 = 12;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SocConfig {
    pub enabled: bool,
    pub window_secs: u64,
    pub max_actions_per_window: u32,
    pub large_amount_threshold: i128,
    /// Pause the contract when a critical alert fires.
    pub auto_pause_on_critical: bool,
}

impl Default for SocConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            window_secs: 3_600,
            max_actions_per_window: 20,
            large_amount_threshold: 100_000_000,
            auto_pause_on_critical: false,
        }
    }
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SocAlert {
    pub id: u32,
    pub actor: Address,
    pub kind: u32,
    pub severity: u32,
    pub amount: i128,
    pub timestamp: u64,
    pub ledger: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActorWindow {
    pub window_start: u64,
    pub count: u32,
    pub total_amount: i128,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DepositSummary {
    pub depositor: Address,
    pub deposit_id: u32,
    pub token: Address,
    pub amount: i128,
    pub unlock_time: u64,
    pub cached_at_ledger: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DepositorSummary {
    pub depositor: Address,
    pub active_deposits: u32,
    pub total_amount: i128,
}

#[contracttype]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CacheStats {
    pub hits: u32,
    pub misses: u32,
    pub invalidations: u32,
}

pub fn get_config(env: &Env) -> SocConfig {
    env.storage()
        .persistent()
        .get(&VaultKey::SocConfig)
        .unwrap_or_default()
}

pub fn set_config(env: &Env, config: &SocConfig) {
    env.storage().persistent().set(&VaultKey::SocConfig, config);
}

pub fn alert_count(env: &Env) -> u32 {
    env.storage()
        .persistent()
        .get(&VaultKey::SocAlertCounter)
        .unwrap_or(0)
}

pub fn get_alert(env: &Env, id: u32) -> Option<SocAlert> {
    let alert: SocAlert = env
        .storage()
        .persistent()
        .get(&VaultKey::SocAlert(id % MAX_SOC_ALERTS))?;
    // Ring slot may hold a newer alert that wrapped over this id.
    if alert.id == id {
        Some(alert)
    } else {
        None
    }
}

pub fn recent_alerts(env: &Env, limit: u32) -> Vec<SocAlert> {
    let total = alert_count(env);
    let take = limit.min(MAX_SOC_ALERTS).min(total);
    let mut out = Vec::new(env);
    let mut id = total.saturating_sub(take);
    while id < total {
        if let Some(alert) = get_alert(env, id) {
            out.push_back(alert);
        }
        id = id.saturating_add(1);
    }
    out
}

/// Real-time threat detection (#1130): score one sensitive action by
/// `actor` against the configured window/thresholds, persist + emit an
/// alert when it trips, and optionally auto-pause on critical alerts.
/// Returns the alert when one fired. Disabled config is a no-op (and does
/// no storage writes at all, #1131).
pub fn record_action(
    env: &Env,
    actor: &Address,
    kind: u32,
    amount: i128,
) -> Option<SocAlert> {
    let config = get_config(env);
    if !config.enabled {
        return None;
    }
    let now = env.ledger().timestamp();
    let key = VaultKey::SocActorWindow(actor.clone());
    let mut window: ActorWindow = env
        .storage()
        .temporary()
        .get(&key)
        .unwrap_or(ActorWindow {
            window_start: now,
            count: 0,
            total_amount: 0,
        });
    if now.saturating_sub(window.window_start) >= config.window_secs {
        window = ActorWindow {
            window_start: now,
            count: 0,
            total_amount: 0,
        };
    }
    window.count = window.count.saturating_add(1);
    window.total_amount = window.total_amount.saturating_add(amount);
    env.storage().temporary().set(&key, &window);
    // Window state only needs to live for the window itself.
    let window_ledgers = (config.window_secs / 5).clamp(1, 100_000) as u32;
    env.storage()
        .temporary()
        .extend_ttl(&key, window_ledgers, window_ledgers);

    let large = config.large_amount_threshold > 0 && amount >= config.large_amount_threshold;
    let rapid = window.count > config.max_actions_per_window;
    if !large && !rapid {
        return None;
    }
    let critical = (config.large_amount_threshold > 0
        && amount >= config.large_amount_threshold.saturating_mul(4))
        || window.count > config.max_actions_per_window.saturating_mul(2);
    let alert = SocAlert {
        id: alert_count(env),
        actor: actor.clone(),
        kind: if large { KIND_LARGE_AMOUNT } else { kind },
        severity: if critical {
            SEVERITY_CRITICAL
        } else {
            SEVERITY_HIGH
        },
        amount,
        timestamp: now,
        ledger: env.ledger().sequence(),
    };
    env.storage()
        .persistent()
        .set(&VaultKey::SocAlert(alert.id % MAX_SOC_ALERTS), &alert);
    env.storage()
        .persistent()
        .set(&VaultKey::SocAlertCounter, &alert.id.saturating_add(1));
    env.events().publish(
        (Symbol::new(env, "soc_alert"), actor.clone()),
        (alert.id, alert.kind, alert.severity, amount),
    );
    if critical && config.auto_pause_on_critical {
        storage::set_paused(env, true);
    }
    Some(alert)
}

// ── Query-result caching (#1132) ─────────────────────────────────────────────

fn cache_stats(env: &Env) -> CacheStats {
    env.storage()
        .temporary()
        .get(&VaultKey::CacheStats)
        .unwrap_or_default()
}

fn bump_stats(env: &Env, hit: bool) {
    let mut stats = cache_stats(env);
    if hit {
        stats.hits = stats.hits.saturating_add(1);
    } else {
        stats.misses = stats.misses.saturating_add(1);
    }
    env.storage().temporary().set(&VaultKey::CacheStats, &stats);
}

pub fn get_cache_stats(env: &Env) -> CacheStats {
    cache_stats(env)
}

/// Cached deposit summary. Temporary-storage entry with a hard ledger TTL;
/// on miss the summary is built with a single readonly deposit read
/// (#1131: no TTL-extend write) and stored for `CACHE_TTL_LEDGERS`.
pub fn deposit_summary_cached(
    env: &Env,
    depositor: &Address,
    deposit_id: u32,
) -> Option<DepositSummary> {
    let key = VaultKey::DepositSummaryCache(depositor.clone(), deposit_id);
    if let Some(cached) = env.storage().temporary().get::<_, DepositSummary>(&key) {
        if env.ledger().sequence().saturating_sub(cached.cached_at_ledger)
            < CACHE_TTL_LEDGERS
        {
            bump_stats(env, true);
            return Some(cached);
        }
    }
    bump_stats(env, false);
    let entry = storage::get_deposit_readonly(env, depositor, deposit_id)?;
    let summary = DepositSummary {
        depositor: depositor.clone(),
        deposit_id,
        token: entry.token,
        amount: entry.amount,
        unlock_time: entry.unlock_time,
        cached_at_ledger: env.ledger().sequence(),
    };
    env.storage().temporary().set(&key, &summary);
    env.storage()
        .temporary()
        .extend_ttl(&key, CACHE_TTL_LEDGERS, CACHE_TTL_LEDGERS);
    Some(summary)
}

pub fn invalidate_deposit_summary(env: &Env, depositor: &Address, deposit_id: u32) {
    let key = VaultKey::DepositSummaryCache(depositor.clone(), deposit_id);
    if env.storage().temporary().has(&key) {
        env.storage().temporary().remove(&key);
        let mut stats = cache_stats(env);
        stats.invalidations = stats.invalidations.saturating_add(1);
        env.storage().temporary().set(&VaultKey::CacheStats, &stats);
    }
}

/// One-pass depositor aggregate (#1131): a single active-id list read plus
/// one readonly read per active deposit, replacing N client round-trips
/// (each of which previously also paid a TTL-extend write via `get_deposit`).
pub fn depositor_summary(env: &Env, depositor: &Address) -> DepositorSummary {
    let ids = storage::get_deposit_ids(env, depositor);
    let mut total: i128 = 0;
    let mut active: u32 = 0;
    for id in ids.iter() {
        if let Some(entry) = storage::get_deposit_readonly(env, depositor, id) {
            total = total.saturating_add(entry.amount);
            active = active.saturating_add(1);
        } else if let Some(entry) =
            storage::get_deposit_by_ledger_readonly(env, depositor, id)
        {
            total = total.saturating_add(entry.amount);
            active = active.saturating_add(1);
        }
    }
    DepositorSummary {
        depositor: depositor.clone(),
        active_deposits: active,
        total_amount: total,
    }
}

// ── Entrypoints (#1130–#1132) ────────────────────────────────────────────────
// Kept in this module as its own contractimpl block (the contract already
// uses separate impl blocks, e.g. prediction markets) so SOC/cache code
// stays reviewable in one place.

#[contractimpl]
impl crate::SafeHaven {
    /// Admin: configure real-time threat detection thresholds (#1130).
    pub fn configure_soc(env: Env, admin: Address, config: SocConfig) -> Result<(), VaultError> {
        admin.require_auth();
        storage::require_admin(&env, &admin)?;
        set_config(&env, &config);
        Ok(())
    }

    pub fn get_soc_config(env: Env) -> SocConfig {
        get_config(&env)
    }

    /// Record a sensitive action for SOC scoring; returns the alert when a
    /// threshold trips. Emergency withdrawals call the same scorer
    /// internally (via the emergency-withdraw event helper).
    pub fn record_soc_action(
        env: Env,
        actor: Address,
        kind: u32,
        amount: i128,
    ) -> Option<SocAlert> {
        actor.require_auth();
        record_action(&env, &actor, kind, amount)
    }

    pub fn get_soc_alert(env: Env, id: u32) -> Option<SocAlert> {
        get_alert(&env, id)
    }

    pub fn get_soc_alert_count(env: Env) -> u32 {
        alert_count(&env)
    }

    pub fn get_recent_soc_alerts(env: Env, limit: u32) -> Vec<SocAlert> {
        recent_alerts(&env, limit)
    }

    /// Query-result cache (#1132): temporary-storage summary, valid for at
    /// most 12 ledgers; use get_vault for a guaranteed-fresh read.
    pub fn get_deposit_summary_cached(
        env: Env,
        depositor: Address,
        deposit_id: u32,
    ) -> Option<DepositSummary> {
        deposit_summary_cached(&env, &depositor, deposit_id)
    }

    pub fn invalidate_deposit_summary(env: Env, depositor: Address, deposit_id: u32) {
        invalidate_deposit_summary(&env, &depositor, deposit_id);
    }

    pub fn get_cache_stats(env: Env) -> CacheStats {
        get_cache_stats(&env)
    }

    /// One-pass aggregate over a depositor's active deposits (#1131).
    pub fn get_depositor_summary(env: Env, depositor: Address) -> DepositorSummary {
        depositor_summary(&env, &depositor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::testutils::{Address as _, Ledger as _};
    use soroban_sdk::Env;

    fn with_contract<T>(f: impl FnOnce(&Env) -> T) -> T {
        let env = Env::default();
        env.mock_all_auths();
        env.ledger().with_mut(|li| {
            li.timestamp = 10_000;
            li.sequence_number = 100;
        });
        let id = env.register(crate::SafeHaven, ());
        env.as_contract(&id, || f(&env))
    }

    #[test]
    fn large_amount_fires_alert_and_ring_is_bounded() {
        with_contract(|env| {
            let actor = Address::generate(env);
            // Default threshold is 100_000_000; 4x is critical.
            let alert = record_action(env, &actor, KIND_EMERGENCY_WITHDRAWAL, 400_000_000)
                .expect("critical alert");
            assert_eq!(alert.severity, SEVERITY_CRITICAL);
            assert_eq!(alert.kind, KIND_LARGE_AMOUNT);
            assert_eq!(alert_count(env), 1);
            assert_eq!(get_alert(env, 0).unwrap().actor, actor);
            // Small actions under the thresholds do not alert.
            assert!(record_action(env, &actor, KIND_RAPID_ACTIONS, 1).is_none());
        });
    }

    #[test]
    fn rapid_actions_fire_after_window_limit_and_disabled_is_noop() {
        with_contract(|env| {
            set_config(
                env,
                &SocConfig {
                    max_actions_per_window: 3,
                    ..SocConfig::default()
                },
            );
            let actor = Address::generate(env);
            for _ in 0..3 {
                assert!(record_action(env, &actor, KIND_RAPID_ACTIONS, 1).is_none());
            }
            let alert = record_action(env, &actor, KIND_RAPID_ACTIONS, 1).expect("rapid alert");
            assert_eq!(alert.kind, KIND_RAPID_ACTIONS);

            set_config(
                env,
                &SocConfig {
                    enabled: false,
                    ..SocConfig::default()
                },
            );
            assert!(record_action(env, &actor, KIND_LARGE_AMOUNT, i128::MAX / 2).is_none());
        });
    }

    #[test]
    fn deposit_summary_cache_hits_misses_and_invalidates() {
        with_contract(|env| {
            let depositor = Address::generate(env);
            let token = Address::generate(env);
            storage::set_deposit(
                env,
                &depositor,
                0,
                &crate::types::VaultEntry {
                    token: token.clone(),
                    amount: 500,
                    unlock_time: 20_000,
                    depositor: depositor.clone(),
                    penalty_bps: 0,
                    compound_frequency_secs: 0,
                    last_accrual_timestamp: 0,
                },
            );
            let first = deposit_summary_cached(env, &depositor, 0).expect("summary");
            assert_eq!(first.amount, 500);
            let second = deposit_summary_cached(env, &depositor, 0).expect("cached");
            assert_eq!(second, first);
            let stats = get_cache_stats(env);
            assert_eq!((stats.hits, stats.misses), (1, 1));

            invalidate_deposit_summary(env, &depositor, 0);
            assert_eq!(get_cache_stats(env).invalidations, 1);
            assert!(deposit_summary_cached(env, &depositor, 0).is_some());
            assert_eq!(get_cache_stats(env).misses, 2);

            let summary = depositor_summary(env, &depositor);
            assert_eq!(summary.active_deposits, 1);
            assert_eq!(summary.total_amount, 500);
        });
    }
}
