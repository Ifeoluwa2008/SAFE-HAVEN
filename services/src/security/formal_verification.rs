//! Formal verification harness (Issue #1128).
//!
//! Mathematical property proofs, in the form this codebase can actually
//! run in CI:
//!
//! 1. **Invariants** over a vault state snapshot — solvency, non-negative
//!    balances, liabilities equal to the sum of balances, and no pending
//!    withdrawals while paused.  [`check_invariants`] is pure and can be
//!    pointed at any state the contract or services produce.
//! 2. **Exhaustive bounded model checking.**  [`model_check`] explores
//!    every reachable state of a small vault model (two accounts,
//!    deposit / withdraw / pause / unpause) up to a depth bound and
//!    asserts the invariants in each one.  A violation comes back with
//!    the exact action trace that reaches it — a counterexample, not a
//!    failing assertion with no context.  The model is parameterised so
//!    a deliberately broken variant (withdrawals allowed while paused,
//!    unbacked minting) can be checked to prove the checker actually
//!    catches the bug class it claims to.
//! 3. **Proof obligations.**  [`ProofObligations`] tracks each property
//!    the system claims, whether it is proven by the model checker,
//!    assumed, or failed, so "verified" is an auditable list rather than
//!    a vibe.

use serde::Serialize;
use std::collections::{BTreeMap, HashSet, VecDeque};

/// Snapshot of vault accounting, as produced by contract/service reads.
#[derive(Debug, Clone, Default, Serialize)]
pub struct VaultState {
    /// Assets actually held.
    pub total_assets: i128,
    /// Sum the vault owes its users.
    pub total_liabilities: i128,
    pub balances: BTreeMap<String, i128>,
    pub paused: bool,
    pub pending_withdrawals: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Violation {
    /// Liabilities exceed assets: the vault cannot pay everyone.
    Insolvent { assets: i128, liabilities: i128 },
    NegativeBalance { account: String, balance: i128 },
    /// Recorded liabilities disagree with the sum of account balances.
    LiabilityMismatch { recorded: i128, summed: i128 },
    /// Withdrawals are queued while the vault is paused.
    WithdrawalsWhilePaused { pending: u64 },
}

/// Check every accounting invariant against a state snapshot.
pub fn check_invariants(state: &VaultState) -> Vec<Violation> {
    let mut violations = Vec::new();
    if state.total_liabilities > state.total_assets {
        violations.push(Violation::Insolvent {
            assets: state.total_assets,
            liabilities: state.total_liabilities,
        });
    }
    let mut summed: i128 = 0;
    for (account, balance) in &state.balances {
        if *balance < 0 {
            violations.push(Violation::NegativeBalance {
                account: account.clone(),
                balance: *balance,
            });
        }
        summed += balance;
    }
    if summed != state.total_liabilities {
        violations.push(Violation::LiabilityMismatch {
            recorded: state.total_liabilities,
            summed,
        });
    }
    if state.paused && state.pending_withdrawals > 0 {
        violations.push(Violation::WithdrawalsWhilePaused {
            pending: state.pending_withdrawals,
        });
    }
    violations
}

// ── Bounded model checking ───────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Action {
    DepositA,
    DepositB,
    WithdrawA,
    WithdrawB,
    Pause,
    Unpause,
}

/// Model parameters.  The defaults describe the intended contract; the
/// flags exist so tests (and audits) can verify the checker catches the
/// broken variants.
#[derive(Debug, Clone, Copy)]
pub struct ModelConfig {
    pub deposit_amount: i128,
    pub max_balance_per_account: i128,
    /// Bug variant: withdrawals ignore the pause flag.
    pub allow_withdraw_when_paused: bool,
    /// Bug variant: deposits credit balances without taking assets.
    pub unbacked_deposits: bool,
}

impl Default for ModelConfig {
    fn default() -> Self {
        Self {
            deposit_amount: 10,
            max_balance_per_account: 30,
            allow_withdraw_when_paused: false,
            unbacked_deposits: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ModelState {
    balance_a: i128,
    balance_b: i128,
    assets: i128,
    paused: bool,
    pending_withdrawals: u64,
}

impl ModelState {
    fn to_vault_state(&self) -> VaultState {
        let mut balances = BTreeMap::new();
        balances.insert("A".to_string(), self.balance_a);
        balances.insert("B".to_string(), self.balance_b);
        VaultState {
            total_assets: self.assets,
            total_liabilities: self.balance_a + self.balance_b,
            balances,
            paused: self.paused,
            pending_withdrawals: self.pending_withdrawals,
        }
    }

    fn step(&self, action: Action, cfg: &ModelConfig) -> Option<ModelState> {
        let mut next = *self;
        match action {
            Action::DepositA | Action::DepositB => {
                if self.paused {
                    return None;
                }
                let balance = if action == Action::DepositA {
                    &mut next.balance_a
                } else {
                    &mut next.balance_b
                };
                if *balance + cfg.deposit_amount > cfg.max_balance_per_account {
                    return None;
                }
                *balance += cfg.deposit_amount;
                if !cfg.unbacked_deposits {
                    next.assets += cfg.deposit_amount;
                }
            }
            Action::WithdrawA | Action::WithdrawB => {
                let balance = if action == Action::WithdrawA {
                    self.balance_a
                } else {
                    self.balance_b
                };
                if balance < cfg.deposit_amount {
                    return None;
                }
                if self.paused && !cfg.allow_withdraw_when_paused {
                    return None;
                }
                if self.paused {
                    // The withdrawal is queued against a paused vault:
                    // exactly the state the invariant forbids.
                    next.pending_withdrawals += 1;
                }
                if action == Action::WithdrawA {
                    next.balance_a -= cfg.deposit_amount;
                } else {
                    next.balance_b -= cfg.deposit_amount;
                }
                next.assets -= cfg.deposit_amount;
            }
            Action::Pause => {
                if self.paused {
                    return None;
                }
                next.paused = true;
            }
            Action::Unpause => {
                if !self.paused {
                    return None;
                }
                next.paused = false;
                next.pending_withdrawals = 0;
            }
        }
        Some(next)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Counterexample {
    /// Action trace from the initial state to the violating state.
    pub trace: Vec<Action>,
    pub violations: Vec<Violation>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelCheckReport {
    pub states_explored: usize,
    pub max_depth: usize,
    pub counterexamples: Vec<Counterexample>,
}

impl ModelCheckReport {
    pub fn is_proven(&self) -> bool {
        self.counterexamples.is_empty()
    }
}

/// Exhaustively explore the model to `max_depth` actions, asserting the
/// invariants in every reachable state (breadth-first, so the first
/// counterexample for each violation kind is a shortest trace).
pub fn model_check(cfg: &ModelConfig, max_depth: usize) -> ModelCheckReport {
    let initial = ModelState {
        balance_a: 0,
        balance_b: 0,
        assets: 0,
        paused: false,
        pending_withdrawals: 0,
    };
    let actions = [
        Action::DepositA,
        Action::DepositB,
        Action::WithdrawA,
        Action::WithdrawB,
        Action::Pause,
        Action::Unpause,
    ];
    let mut visited: HashSet<ModelState> = HashSet::new();
    let mut queue: VecDeque<(ModelState, Vec<Action>)> = VecDeque::new();
    visited.insert(initial);
    queue.push_back((initial, Vec::new()));
    let mut counterexamples = Vec::new();

    while let Some((state, trace)) = queue.pop_front() {
        let violations = check_invariants(&state.to_vault_state());
        if !violations.is_empty() {
            counterexamples.push(Counterexample {
                trace: trace.clone(),
                violations,
            });
            continue; // do not expand past a broken state
        }
        if trace.len() >= max_depth {
            continue;
        }
        for action in actions {
            if let Some(next) = state.step(action, cfg) {
                if visited.insert(next) {
                    let mut next_trace = trace.clone();
                    next_trace.push(action);
                    queue.push_back((next, next_trace));
                }
            }
        }
    }

    ModelCheckReport {
        states_explored: visited.len(),
        max_depth,
        counterexamples,
    }
}

// ── Proof obligations ────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ObligationStatus {
    /// Discharged by the model checker / invariant suite.
    Proven,
    /// Relied upon but not proven here (e.g. host/SDK guarantees).
    Assumed,
    Failed,
    Open,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProofObligation {
    pub name: String,
    pub statement: String,
    pub status: ObligationStatus,
}

#[derive(Default)]
pub struct ProofObligations {
    obligations: Vec<ProofObligation>,
}

impl ProofObligations {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, name: &str, statement: &str, status: ObligationStatus) {
        self.obligations.push(ProofObligation {
            name: name.to_string(),
            statement: statement.to_string(),
            status,
        });
    }

    /// The standard vault obligations, discharged against a model-check
    /// report: solvency/pause properties are `Proven` exactly when the
    /// checker found no counterexample.
    pub fn standard_vault_obligations(report: &ModelCheckReport) -> Self {
        let status = if report.is_proven() {
            ObligationStatus::Proven
        } else {
            ObligationStatus::Failed
        };
        let mut obligations = Self::new();
        obligations.add(
            "solvency",
            "total liabilities never exceed total assets",
            status,
        );
        obligations.add(
            "non-negative-balances",
            "no account balance is ever negative",
            status,
        );
        obligations.add(
            "liability-accounting",
            "recorded liabilities equal the sum of account balances",
            status,
        );
        obligations.add(
            "pause-blocks-withdrawals",
            "no withdrawal is pending while the vault is paused",
            status,
        );
        obligations.add(
            "host-authentication",
            "the host enforces require_auth for the acting account",
            ObligationStatus::Assumed,
        );
        obligations
    }

    pub fn all(&self) -> &[ProofObligation] {
        &self.obligations
    }

    pub fn unproven(&self) -> Vec<&ProofObligation> {
        self.obligations
            .iter()
            .filter(|o| matches!(o.status, ObligationStatus::Open | ObligationStatus::Failed))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invariants_catch_insolvency_and_mismatch() {
        let mut balances = BTreeMap::new();
        balances.insert("A".to_string(), 100);
        balances.insert("B".to_string(), -5);
        let state = VaultState {
            total_assets: 50,
            total_liabilities: 90,
            balances,
            paused: true,
            pending_withdrawals: 2,
        };
        let violations = check_invariants(&state);
        assert!(violations.contains(&Violation::Insolvent {
            assets: 50,
            liabilities: 90
        }));
        assert!(violations.contains(&Violation::NegativeBalance {
            account: "B".to_string(),
            balance: -5
        }));
        assert!(violations.contains(&Violation::LiabilityMismatch {
            recorded: 90,
            summed: 95
        }));
        assert!(violations.contains(&Violation::WithdrawalsWhilePaused { pending: 2 }));
    }

    #[test]
    fn healthy_state_has_no_violations() {
        let mut balances = BTreeMap::new();
        balances.insert("A".to_string(), 40);
        let state = VaultState {
            total_assets: 40,
            total_liabilities: 40,
            balances,
            paused: false,
            pending_withdrawals: 0,
        };
        assert!(check_invariants(&state).is_empty());
    }

    #[test]
    fn intended_model_is_proven_to_depth_8() {
        let report = model_check(&ModelConfig::default(), 8);
        assert!(report.is_proven(), "{:?}", report.counterexamples);
        assert!(report.states_explored > 20, "{}", report.states_explored);
        let obligations = ProofObligations::standard_vault_obligations(&report);
        assert!(obligations.unproven().is_empty());
    }

    #[test]
    fn checker_catches_withdraw_while_paused() {
        let cfg = ModelConfig {
            allow_withdraw_when_paused: true,
            ..ModelConfig::default()
        };
        let report = model_check(&cfg, 8);
        assert!(!report.is_proven());
        let first = &report.counterexamples[0];
        assert!(first
            .violations
            .iter()
            .any(|v| matches!(v, Violation::WithdrawalsWhilePaused { .. })));
        // Shortest trace: deposit, pause, withdraw.
        assert_eq!(first.trace.len(), 3);
        assert_eq!(first.trace[1], Action::Pause);
    }

    #[test]
    fn checker_catches_unbacked_deposits() {
        let cfg = ModelConfig {
            unbacked_deposits: true,
            ..ModelConfig::default()
        };
        let report = model_check(&cfg, 8);
        assert!(!report.is_proven());
        assert!(report.counterexamples[0]
            .violations
            .iter()
            .any(|v| matches!(v, Violation::Insolvent { .. })));
        let obligations = ProofObligations::standard_vault_obligations(&report);
        assert_eq!(obligations.unproven().len(), 4);
    }
}
