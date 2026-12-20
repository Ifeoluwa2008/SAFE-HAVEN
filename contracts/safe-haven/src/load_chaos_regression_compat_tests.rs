//! Load, chaos, regression, and compatibility-matrix tests.
//!
//! Covers issues #1114 (load tests), #1115 (chaos tests), #1116
//! (regression tests), and #1117 (compatibility matrix). These exercise the
//! public client surface only, with the current `deposit` signature
//! (including the optional renewable-energy percentage), so they pin the
//! behavior external callers actually observe.
//!
//! Run one family at a time:
//!   cargo test -p safe-haven -- load_
//!   cargo test -p safe-haven -- chaos_
//!   cargo test -p safe-haven -- regression_
//!   cargo test -p safe-haven -- compat_

#![cfg(test)]

extern crate std;

use soroban_sdk::{
    testutils::{Address as _, Ledger, LedgerInfo},
    token::{Client as TokenClient, StellarAssetClient},
    Address, Env, String, Vec,
};

use crate::{
    constants::{MAX_BATCH_SIZE, MAX_DEPOSIT_AMOUNT, MAX_LOCK_DURATION_SECS, MIN_LOCK_DURATION_SECS},
    contract::{SafeHaven, SafeHavenClient},
    errors::VaultError,
};

struct Fixture {
    env: Env,
    vault: SafeHavenClient<'static>,
    token: Address,
    admin: Address,
    fee_recipient: Address,
}

fn setup() -> Fixture {
    setup_with_limits(None, None)
}

fn setup_with_limits(max_deposit: Option<i128>, max_lock_secs: Option<u64>) -> Fixture {
    let env = Env::default();
    env.mock_all_auths();
    let vault_id = env.register(SafeHaven, ());
    let vault = SafeHavenClient::new(&env, &vault_id);
    let admin = Address::generate(&env);
    let fee_recipient = Address::generate(&env);
    let token = env.register_stellar_asset_contract_v2(admin.clone()).address();
    vault.initialize(&admin, &fee_recipient, &max_deposit, &max_lock_secs);
    Fixture { env, vault, token, admin, fee_recipient }
}

impl Fixture {
    fn funded_user(&self, amount: i128) -> Address {
        let user = Address::generate(&self.env);
        StellarAssetClient::new(&self.env, &self.token).mint(&user, &amount);
        user
    }
    fn balance(&self, user: &Address) -> i128 {
        TokenClient::new(&self.env, &self.token).balance(user)
    }
    fn unlock_in(&self, secs: u64) -> u64 {
        self.env.ledger().timestamp() + secs
    }
    fn deposit(&self, user: &Address, amount: i128, unlock_time: u64) -> u32 {
        self.vault.deposit(user, &self.token, &amount, &unlock_time, &0, &None)
    }
    fn advance_time(&self, secs: u64) {
        self.env.ledger().set(LedgerInfo {
            timestamp: self.env.ledger().timestamp() + secs,
            protocol_version: self.env.ledger().protocol_version(),
            sequence_number: self.env.ledger().sequence(),
            network_id: Default::default(),
            base_reserve: 10,
            min_temp_entry_ttl: 16,
            min_persistent_entry_ttl: 4096,
            max_entry_ttl: 33_000_000,
        });
    }
}

// ── #1114 load tests: high-traffic scenarios ────────────────────────────────

#[test]
fn load_many_depositors_each_with_multiple_deposits() {
    let f = setup();
    let unlock = f.unlock_in(3600);
    let mut users: Vec<Address> = Vec::new(&f.env);
    // 30 depositors x 2 deposits = 60 concurrent vault entries.
    for _ in 0..30 {
        let user = f.funded_user(10_000);
        assert_eq!(f.deposit(&user, 1_000, unlock), 0);
        assert_eq!(f.deposit(&user, 2_000, unlock), 1);
        users.push_back(user);
    }
    assert_eq!(f.vault.get_depositor_count(), 30);
    for user in users.iter() {
        let ids = f.vault.get_deposit_ids(&user);
        assert_eq!(ids.len(), 2);
        assert_eq!(f.vault.get_vault(&user, &0).unwrap().amount, 1_000);
        assert_eq!(f.vault.get_vault(&user, &1).unwrap().amount, 2_000);
        assert_eq!(f.balance(&user), 7_000);
    }
    // Pagination stays consistent under load: pages tile the full set.
    let page1 = f.vault.get_depositors(&0, &10);
    let page2 = f.vault.get_depositors(&10, &10);
    let page3 = f.vault.get_depositors(&20, &10);
    assert_eq!(page1.total_count, 30);
    assert_eq!(page1.items.len(), 10);
    assert_eq!(page2.items.len(), 10);
    assert_eq!(page3.items.len(), 10);
    let past_end = f.vault.get_depositors(&30, &10);
    assert_eq!(past_end.items.len(), 0);
    assert_eq!(past_end.total_count, 30);
}

#[test]
fn load_single_depositor_many_deposits_ids_stay_sequential() {
    let f = setup();
    let user = f.funded_user(1_000_000);
    let unlock = f.unlock_in(3600);
    for expected_id in 0..40u32 {
        assert_eq!(f.deposit(&user, 100, unlock), expected_id);
    }
    assert_eq!(f.vault.get_deposit_ids(&user).len(), 40);
    assert_eq!(f.vault.get_depositor_count(), 1);
    // Batch reads clamp at MAX_BATCH_SIZE even when asked for more.
    let mut depositors: Vec<Address> = Vec::new(&f.env);
    for _ in 0..(MAX_BATCH_SIZE + 5) {
        depositors.push_back(user.clone());
    }
    let batch = f.vault.get_vault_batch(&depositors, &0);
    assert_eq!(batch.len(), MAX_BATCH_SIZE);
}

#[test]
fn load_mass_withdrawal_after_unlock_restores_balances() {
    let f = setup();
    let unlock = f.unlock_in(3600);
    let mut users: Vec<Address> = Vec::new(&f.env);
    for _ in 0..20 {
        let user = f.funded_user(5_000);
        f.deposit(&user, 5_000, unlock);
        users.push_back(user);
    }
    f.advance_time(3600);
    for user in users.iter() {
        f.vault.withdraw(&user, &0);
        assert_eq!(f.balance(&user), 5_000);
        assert!(f.vault.get_vault(&user, &0).is_none());
    }
    assert_eq!(f.vault.get_depositor_count(), 0);
}

// ── #1115 chaos tests: injected failures must not corrupt state ─────────────

#[test]
fn chaos_pause_mid_load_blocks_writes_and_preserves_state() {
    let f = setup();
    let user = f.funded_user(10_000);
    let unlock = f.unlock_in(3600);
    f.deposit(&user, 1_000, unlock);

    f.vault.pause(&f.admin);
    assert!(f.vault.is_paused());
    let blocked = f.vault.try_deposit(&user, &f.token, &1_000, &unlock, &0, &None);
    assert_eq!(blocked, Err(Ok(VaultError::ContractPaused)));
    // Existing state is untouched by the rejected write.
    assert_eq!(f.vault.get_deposit_ids(&user).len(), 1);
    assert_eq!(f.balance(&user), 9_000);

    f.vault.unpause(&f.admin);
    assert!(!f.vault.is_paused());
    assert_eq!(f.deposit(&user, 1_000, unlock), 1);
}

#[test]
fn chaos_emergency_lockdown_blocks_deposit_and_withdraw_then_recovers() {
    let f = setup();
    let user = f.funded_user(10_000);
    let unlock = f.unlock_in(3600);
    f.deposit(&user, 1_000, unlock);
    f.advance_time(3600);

    f.vault.activate_lockdown(&f.admin, &String::from_str(&f.env, "chaos drill"));
    assert!(f.vault.is_emergency_lockdown());
    assert!(f.vault.try_withdraw(&user, &0).is_err());
    assert!(f
        .vault
        .try_deposit(&user, &f.token, &1_000, &f.unlock_in(3600), &0, &None)
        .is_err());
    // Funds are still recorded, not lost, during lockdown.
    assert_eq!(f.vault.get_vault(&user, &0).unwrap().amount, 1_000);

    f.vault.deactivate_lockdown(&f.admin);
    assert!(!f.vault.is_emergency_lockdown());
    assert_eq!(f.vault.get_lockdown_history().len(), 1);
    f.vault.withdraw(&user, &0);
    assert_eq!(f.balance(&user), 10_000);
}

#[test]
fn chaos_invalid_inputs_interleaved_with_valid_deposits() {
    let f = setup();
    let user = f.funded_user(10_000);
    let unlock = f.unlock_in(3600);
    f.deposit(&user, 1_000, unlock);

    // A burst of malformed calls between valid ones.
    assert_eq!(
        f.vault.try_deposit(&user, &f.token, &0, &unlock, &0, &None),
        Err(Ok(VaultError::InvalidAmount))
    );
    assert_eq!(
        f.vault.try_deposit(&user, &f.token, &-5, &unlock, &0, &None),
        Err(Ok(VaultError::InvalidAmount))
    );
    assert_eq!(
        f.vault
            .try_deposit(&user, &f.token, &(MAX_DEPOSIT_AMOUNT + 1), &unlock, &0, &None),
        Err(Ok(VaultError::AmountTooLarge))
    );
    assert_eq!(
        f.vault.try_deposit(&user, &f.token, &1_000, &unlock, &10_001, &None),
        Err(Ok(VaultError::InvalidPenaltyBps))
    );
    assert_eq!(
        f.vault.try_deposit(&user, &f.token, &1_000, &unlock, &0, &Some(101)),
        Err(Ok(VaultError::InvalidRenewableEnergyPercent))
    );
    assert!(f.vault.try_withdraw(&user, &99).is_err());

    // Nothing was recorded or moved by the failures; the next valid
    // deposit gets the next sequential id.
    assert_eq!(f.vault.get_deposit_ids(&user).len(), 1);
    assert_eq!(f.balance(&user), 9_000);
    assert_eq!(f.deposit(&user, 1_000, unlock), 1);
}

#[test]
fn chaos_double_withdraw_and_early_withdraw_are_rejected() {
    let f = setup();
    let user = f.funded_user(10_000);
    let unlock = f.unlock_in(3600);
    f.deposit(&user, 1_000, unlock);

    assert_eq!(
        f.vault.try_withdraw(&user, &0),
        Err(Ok(VaultError::FundsStillLocked))
    );
    f.advance_time(3599);
    assert_eq!(
        f.vault.try_withdraw(&user, &0),
        Err(Ok(VaultError::FundsStillLocked))
    );
    f.advance_time(1);
    f.vault.withdraw(&user, &0);
    assert_eq!(f.balance(&user), 10_000);
    // Second withdrawal of the same id cannot pay out again.
    assert!(f.vault.try_withdraw(&user, &0).is_err());
    assert_eq!(f.balance(&user), 10_000);
}

// ── #1116 regression tests: pinned observable behavior ──────────────────────

#[test]
fn regression_deposit_ids_start_at_zero_and_entry_fields_round_trip() {
    let f = setup();
    let user = f.funded_user(10_000);
    let unlock = f.unlock_in(7200);
    let id = f.vault.deposit(&user, &f.token, &1_234, &unlock, &250, &Some(80));
    assert_eq!(id, 0);
    let entry = f.vault.get_vault(&user, &id).expect("entry should exist");
    assert_eq!(entry.amount, 1_234);
    assert_eq!(entry.unlock_time, unlock);
    assert_eq!(entry.token, f.token);
    assert_eq!(entry.depositor, user);
    assert_eq!(entry.penalty_bps, 250);
}

#[test]
fn regression_default_constants_and_double_initialize_guard() {
    let f = setup();
    assert!(f.vault.is_initialized());
    let (max_deposit, max_lock) = f.vault.get_constants();
    assert_eq!(max_deposit, MAX_DEPOSIT_AMOUNT);
    assert_eq!(max_lock, MAX_LOCK_DURATION_SECS);
    assert_eq!(
        f.vault.try_initialize(&f.admin, &f.fee_recipient, &None, &None),
        Err(Ok(VaultError::AlreadyInitialized))
    );
}

#[test]
fn regression_lock_duration_boundaries() {
    let f = setup();
    let user = f.funded_user(10_000);
    let now = f.env.ledger().timestamp();
    assert_eq!(
        f.vault.try_deposit(&user, &f.token, &100, &now, &0, &None),
        Err(Ok(VaultError::UnlockTimeNotInFuture))
    );
    assert_eq!(
        f.vault
            .try_deposit(&user, &f.token, &100, &(now + MIN_LOCK_DURATION_SECS - 1), &0, &None),
        Err(Ok(VaultError::LockDurationTooShort))
    );
    // Exact minimum and exact maximum are accepted; one past maximum is not.
    f.deposit(&user, 100, now + MIN_LOCK_DURATION_SECS);
    f.deposit(&user, 100, now + MAX_LOCK_DURATION_SECS);
    assert_eq!(
        f.vault
            .try_deposit(&user, &f.token, &100, &(now + MAX_LOCK_DURATION_SECS + 1), &0, &None),
        Err(Ok(VaultError::LockDurationTooLong))
    );
}

#[test]
fn regression_withdraw_exactly_at_unlock_and_redeposit_gets_fresh_id() {
    let f = setup();
    let user = f.funded_user(10_000);
    let unlock = f.unlock_in(3600);
    assert_eq!(f.deposit(&user, 1_000, unlock), 0);
    f.advance_time(3600);
    f.vault.withdraw(&user, &0);
    assert_eq!(f.balance(&user), 10_000);
    // Re-deposit after withdrawal works and does not resurrect the old entry.
    let new_unlock = f.unlock_in(3600);
    let new_id = f.deposit(&user, 2_000, new_unlock);
    assert_eq!(f.vault.get_vault(&user, &new_id).unwrap().amount, 2_000);
    assert_eq!(f.vault.get_deposit_ids(&user).len(), 1);
}

// ── #1117 compatibility matrix ──────────────────────────────────────────────
//
// The matrix dimension that can be exercised in-process is the contract's
// configuration surface: default limits vs custom limits, crossed with
// amount / lock-duration / penalty / renewable-percent boundary values.
// Toolchain/platform dimensions are covered by
// .github/workflows/compatibility-matrix.yml and documented in
// docs/COMPATIBILITY_MATRIX.md.

#[test]
fn compat_custom_limits_matrix() {
    // (max_deposit, max_lock) configurations an operator may deploy with.
    let configs: [(Option<i128>, Option<u64>); 3] = [
        (None, None),
        (Some(5_000), Some(86_400)),
        (Some(100), Some(MIN_LOCK_DURATION_SECS)),
    ];
    for (max_deposit, max_lock) in configs {
        let f = setup_with_limits(max_deposit, max_lock);
        let (effective_deposit, effective_lock) = f.vault.get_constants();
        assert_eq!(effective_deposit, max_deposit.unwrap_or(MAX_DEPOSIT_AMOUNT));
        assert_eq!(effective_lock, max_lock.unwrap_or(MAX_LOCK_DURATION_SECS));

        let user = f.funded_user(1_000_000);
        let now = f.env.ledger().timestamp();
        // At both limits: accepted. One unit past either: rejected.
        f.deposit(&user, effective_deposit.min(1_000_000), now + effective_lock);
        assert_eq!(
            f.vault.try_deposit(
                &user,
                &f.token,
                &(effective_deposit + 1),
                &(now + MIN_LOCK_DURATION_SECS),
                &0,
                &None
            ),
            Err(Ok(VaultError::AmountTooLarge))
        );
        assert_eq!(
            f.vault.try_deposit(
                &user,
                &f.token,
                &1,
                &(now + effective_lock + 1),
                &0,
                &None
            ),
            Err(Ok(VaultError::LockDurationTooLong))
        );
    }
}

#[test]
fn compat_penalty_and_renewable_percent_matrix() {
    let f = setup();
    let user = f.funded_user(100_000);
    let unlock = f.unlock_in(3600);
    // Boundary values of both percentage-style parameters are accepted...
    for penalty_bps in [0u32, 1, 5_000, 10_000] {
        for renewable in [None, Some(0), Some(50), Some(100)] {
            let id = f
                .vault
                .deposit(&user, &f.token, &100, &unlock, &penalty_bps, &renewable);
            assert_eq!(f.vault.get_vault(&user, &id).unwrap().penalty_bps, penalty_bps);
        }
    }
    // ...and the first value past each bound is rejected.
    assert_eq!(
        f.vault.try_deposit(&user, &f.token, &100, &unlock, &10_001, &None),
        Err(Ok(VaultError::InvalidPenaltyBps))
    );
    assert_eq!(
        f.vault.try_deposit(&user, &f.token, &100, &unlock, &0, &Some(101)),
        Err(Ok(VaultError::InvalidRenewableEnergyPercent))
    );
}
