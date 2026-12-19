//! State verification tests (issue #1110).
//!
//! These tests verify *consistency after operations*: token conservation
//! across depositor / contract / fee-recipient balances, deposit-id and
//! depositor-index bookkeeping, penalty splitting into the rewards pool,
//! and that failed operations and read-only queries leave state unchanged.
//! They complement `test.rs`, which covers individual entrypoints.

#![cfg(test)]

extern crate std;

use soroban_sdk::{
    testutils::{Address as _, Ledger, LedgerInfo},
    token::{Client as TokenClient, StellarAssetClient},
    Address, Env, Vec,
};

use crate::{
    contract::{SafeHaven, SafeHavenClient},
    errors::VaultError,
};

struct Harness {
    env: Env,
    vault: SafeHavenClient<'static>,
    contract: Address,
    token: Address,
    admin: Address,
    alice: Address,
    bob: Address,
    fee_recipient: Address,
}

impl Harness {
    fn new() -> Self {
        let env = Env::default();
        env.mock_all_auths();
        let contract = env.register(SafeHaven, ());
        let vault = SafeHavenClient::new(&env, &contract);
        let admin = Address::generate(&env);
        let alice = Address::generate(&env);
        let bob = Address::generate(&env);
        let fee_recipient = Address::generate(&env);
        let token = env.register_stellar_asset_contract_v2(admin.clone()).address();
        let asset = StellarAssetClient::new(&env, &token);
        asset.mint(&alice, &10_000);
        asset.mint(&bob, &5_000);
        vault.initialize(&admin, &fee_recipient, &None, &None);
        Self { env, vault, contract, token, admin, alice, bob, fee_recipient }
    }

    fn balance(&self, who: &Address) -> i128 {
        TokenClient::new(&self.env, &self.token).balance(who)
    }

    /// Sum of every balance the test minted: must always equal 15_000.
    fn total_balances(&self) -> i128 {
        self.balance(&self.alice)
            + self.balance(&self.bob)
            + self.balance(&self.contract)
            + self.balance(&self.fee_recipient)
    }

    fn unlock_in(&self, secs: u64) -> u64 {
        self.env.ledger().timestamp() + secs
    }

    fn deposit(&self, who: &Address, amount: i128, penalty_bps: u32) -> u32 {
        self.vault.deposit(who, &self.token, &amount, &self.unlock_in(3_600), &penalty_bps, &None)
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

#[test]
fn state_after_initialize_is_consistent() {
    let h = Harness::new();
    assert!(h.vault.is_initialized());
    assert_eq!(h.vault.get_admin(), Some(h.admin.clone()));
    assert_eq!(h.vault.get_fee_recipient(), Some(h.fee_recipient.clone()));
    assert!(!h.vault.is_paused());
    assert_eq!(h.vault.get_depositor_count(), 0);
    assert_eq!(h.vault.get_rewards_pool(), 0);
    assert_eq!(h.total_balances(), 15_000);

    // Re-initialization is rejected and does not overwrite the admin.
    let other = Address::generate(&h.env);
    assert_eq!(
        h.vault.try_initialize(&other, &other, &None, &None),
        Err(Ok(VaultError::AlreadyInitialized))
    );
    assert_eq!(h.vault.get_admin(), Some(h.admin.clone()));
}

#[test]
fn deposits_conserve_tokens_and_index_depositors() {
    let h = Harness::new();
    let first = h.deposit(&h.alice, 4_000, 0);
    let second = h.deposit(&h.alice, 1_500, 500);
    let bobs = h.deposit(&h.bob, 2_000, 0);

    // IDs are unique per depositor and recorded in order.
    assert_ne!(first, second);
    assert_eq!(h.vault.get_deposit_ids(&h.alice), Vec::from_array(&h.env, [first, second]));
    assert_eq!(h.vault.get_deposit_ids(&h.bob), Vec::from_array(&h.env, [bobs]));

    // Stored entries match the deposits that created them.
    let entry = h.vault.get_vault(&h.alice, &second).expect("entry exists");
    assert_eq!(entry.amount, 1_500);
    assert_eq!(entry.depositor, h.alice);
    assert_eq!(entry.token, h.token);
    assert_eq!(entry.penalty_bps, 500);

    // Balances: contract holds exactly the sum of live entries.
    assert_eq!(h.balance(&h.alice), 10_000 - 5_500);
    assert_eq!(h.balance(&h.bob), 5_000 - 2_000);
    assert_eq!(h.balance(&h.contract), 7_500);
    assert_eq!(h.total_balances(), 15_000);
    assert_eq!(h.vault.get_depositor_count(), 2);
}

#[test]
fn withdraw_after_unlock_restores_balance_and_clears_entry() {
    let h = Harness::new();
    let id = h.deposit(&h.alice, 3_000, 0);

    // Locked withdrawal fails and changes nothing.
    assert_eq!(h.vault.try_withdraw(&h.alice, &id), Err(Ok(VaultError::FundsStillLocked)));
    assert_eq!(h.balance(&h.alice), 7_000);
    assert!(h.vault.get_vault(&h.alice, &id).is_some());

    h.advance_time(3_601);
    h.vault.withdraw(&h.alice, &id);
    assert_eq!(h.balance(&h.alice), 10_000);
    assert_eq!(h.balance(&h.contract), 0);
    assert!(h.vault.get_vault(&h.alice, &id).is_none());
    assert_eq!(h.vault.get_deposit_ids(&h.alice).len(), 0);
    assert_eq!(h.vault.get_depositor_count(), 0);
    assert_eq!(h.total_balances(), 15_000);
}

#[test]
fn cancel_splits_penalty_between_fee_recipient_and_rewards_pool() {
    let h = Harness::new();
    // 2_000 at 1_000 bps penalty => 200 penalty: 30% fee recipient (60),
    // 70% rewards pool (140, retained by the contract), 1_800 refunded.
    let id = h.deposit(&h.alice, 2_000, 1_000);
    h.vault.cancel_deposit(&h.alice, &id);

    assert_eq!(h.balance(&h.alice), 10_000 - 200);
    assert_eq!(h.balance(&h.fee_recipient), 60);
    assert_eq!(h.balance(&h.contract), 140);
    assert_eq!(h.vault.get_rewards_pool(), 140);
    assert!(h.vault.get_vault(&h.alice, &id).is_none());
    assert_eq!(h.vault.get_depositor_count(), 0);
    assert_eq!(h.total_balances(), 15_000);
}

#[test]
fn failed_operations_leave_state_unchanged() {
    let h = Harness::new();
    let id = h.deposit(&h.alice, 1_000, 0);
    let before = (
        h.balance(&h.alice),
        h.balance(&h.contract),
        h.vault.get_deposit_ids(&h.alice),
        h.vault.get_depositor_count(),
    );

    // Invalid amount, past unlock, and unknown deposit id all fail cleanly.
    assert_eq!(
        h.vault.try_deposit(&h.alice, &h.token, &0, &h.unlock_in(3_600), &0, &None),
        Err(Ok(VaultError::InvalidAmount))
    );
    assert_eq!(
        h.vault.try_deposit(&h.alice, &h.token, &100, &h.env.ledger().timestamp(), &0, &None),
        Err(Ok(VaultError::UnlockTimeNotInFuture))
    );
    assert!(h.vault.try_withdraw(&h.alice, &(id + 100)).is_err());

    let after = (
        h.balance(&h.alice),
        h.balance(&h.contract),
        h.vault.get_deposit_ids(&h.alice),
        h.vault.get_depositor_count(),
    );
    assert_eq!(before, after);
    assert_eq!(h.total_balances(), 15_000);
}

#[test]
fn pause_blocks_deposits_until_unpaused() {
    let h = Harness::new();
    // Only the stored admin can pause.
    assert_eq!(h.vault.try_pause(&h.alice), Err(Ok(VaultError::Unauthorized)));
    assert!(!h.vault.is_paused());

    h.vault.pause(&h.admin);
    assert!(h.vault.is_paused());
    assert_eq!(
        h.vault.try_deposit(&h.alice, &h.token, &100, &h.unlock_in(3_600), &0, &None),
        Err(Ok(VaultError::ContractPaused))
    );
    assert_eq!(h.balance(&h.alice), 10_000);
    assert_eq!(h.vault.get_depositor_count(), 0);

    h.vault.unpause(&h.admin);
    assert!(!h.vault.is_paused());
    h.deposit(&h.alice, 100, 0);
    assert_eq!(h.balance(&h.contract), 100);
    assert_eq!(h.total_balances(), 15_000);
}

#[test]
fn read_only_queries_are_idempotent_and_batch_matches_single() {
    let h = Harness::new();
    let first = h.deposit(&h.alice, 1_000, 0);
    let second = h.deposit(&h.alice, 2_000, 0);

    let entry_before = h.vault.get_vault(&h.alice, &first);
    let remaining_before = h.vault.time_remaining(&h.alice, &first);
    for _ in 0..3 {
        assert_eq!(h.vault.get_vault(&h.alice, &first), entry_before);
        assert_eq!(h.vault.time_remaining(&h.alice, &first), remaining_before);
    }
    assert_eq!(h.balance(&h.contract), 3_000);

    // Batch query returns the same entries as single queries, in order.
    let batch = h.vault.get_deposit_batch(
        &h.alice,
        &Vec::from_array(&h.env, [first, second, second + 100]),
    );
    assert_eq!(batch.len(), 3);
    assert_eq!(batch.get(0).unwrap().1, h.vault.get_vault(&h.alice, &first));
    assert_eq!(batch.get(1).unwrap().1, h.vault.get_vault(&h.alice, &second));
    assert_eq!(batch.get(2).unwrap().1, None);

    // Time remaining tracks the ledger clock.
    h.advance_time(600);
    assert_eq!(h.vault.time_remaining(&h.alice, &first), remaining_before - 600);
}
