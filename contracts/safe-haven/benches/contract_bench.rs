//! Contract benchmarking suite (issue #1111).
//!
//! Tracks Soroban resource cost (CPU instructions and memory bytes, the
//! inputs to transaction fees) plus wall-clock time for the core vault
//! operations. Run with:
//!
//! ```bash
//! cargo bench -p safe-haven --bench contract_bench
//! cargo bench -p safe-haven --bench contract_bench -- 50   # 50 iterations
//! ```
//!
//! Each operation is measured on a fresh environment with the budget reset
//! immediately before the call, so setup cost is excluded. Results are
//! printed as a Markdown table suitable for pasting into a PR or recording
//! as a baseline (see docs/BENCHMARKING.md). The process exits non-zero if
//! an operation exceeds the Soroban per-transaction budget ceilings below,
//! so CI can use it as a regression tripwire.

use std::time::Instant;

use safe_haven::{SafeHaven, SafeHavenClient};
use soroban_sdk::{
    testutils::{Address as _, Ledger, LedgerInfo},
    token::StellarAssetClient,
    Address, Env,
};

/// Soroban per-transaction resource ceilings; exceeding either means the
/// operation could not be submitted on-chain at all.
const MAX_CPU_INSTRUCTIONS: u64 = 100_000_000;
const MAX_MEMORY_BYTES: u64 = 100_000_000;

struct Harness {
    env: Env,
    vault: SafeHavenClient<'static>,
    token: Address,
    admin: Address,
    alice: Address,
}

impl Harness {
    fn new() -> Self {
        let env = Env::default();
        env.mock_all_auths();
        let contract = env.register(SafeHaven, ());
        let vault = SafeHavenClient::new(&env, &contract);
        let admin = Address::generate(&env);
        let alice = Address::generate(&env);
        let fee_recipient = Address::generate(&env);
        let token = env.register_stellar_asset_contract_v2(admin.clone()).address();
        StellarAssetClient::new(&env, &token).mint(&alice, &1_000_000);
        vault.initialize(&admin, &fee_recipient, &None, &None);
        Self { env, vault, token, admin, alice }
    }

    fn unlock(&self) -> u64 {
        self.env.ledger().timestamp() + 3_600
    }

    fn deposit(&self, amount: i128) -> u32 {
        self.vault
            .deposit(&self.alice, &self.token, &amount, &self.unlock(), &0, &None)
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

struct Measurement {
    name: &'static str,
    cpu: u64,
    memory: u64,
    wall_micros: u128,
}

fn measure<F>(name: &'static str, iterations: u32, mut setup_and_run: F) -> Measurement
where
    F: FnMut() -> (u64, u64),
{
    let mut cpu_total: u128 = 0;
    let mut memory_total: u128 = 0;
    let started = Instant::now();
    for _ in 0..iterations {
        let (cpu, memory) = setup_and_run();
        cpu_total += cpu as u128;
        memory_total += memory as u128;
    }
    Measurement {
        name,
        cpu: (cpu_total / iterations as u128) as u64,
        memory: (memory_total / iterations as u128) as u64,
        wall_micros: started.elapsed().as_micros() / iterations as u128,
    }
}

fn cost(env: &Env) -> (u64, u64) {
    let budget = env.cost_estimate().budget();
    (budget.cpu_instruction_cost(), budget.memory_bytes_cost())
}

fn main() {
    let iterations: u32 = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse().ok())
        .unwrap_or(10)
        .max(1);

    let mut results = Vec::new();

    results.push(measure("deposit", iterations, || {
        let h = Harness::new();
        h.env.cost_estimate().budget().reset_default();
        h.deposit(1_000);
        cost(&h.env)
    }));

    results.push(measure("deposit (10th, existing depositor)", iterations, || {
        let h = Harness::new();
        for _ in 0..9 {
            h.deposit(1_000);
        }
        h.env.cost_estimate().budget().reset_default();
        h.deposit(1_000);
        cost(&h.env)
    }));

    results.push(measure("get_vault", iterations, || {
        let h = Harness::new();
        let id = h.deposit(1_000);
        h.env.cost_estimate().budget().reset_default();
        let _ = h.vault.get_vault(&h.alice, &id);
        cost(&h.env)
    }));

    results.push(measure("get_deposit_ids (10 deposits)", iterations, || {
        let h = Harness::new();
        for _ in 0..10 {
            h.deposit(1_000);
        }
        h.env.cost_estimate().budget().reset_default();
        let _ = h.vault.get_deposit_ids(&h.alice);
        cost(&h.env)
    }));

    results.push(measure("cancel_deposit (10% penalty)", iterations, || {
        let h = Harness::new();
        let id = h
            .vault
            .deposit(&h.alice, &h.token, &2_000, &h.unlock(), &1_000, &None);
        h.env.cost_estimate().budget().reset_default();
        h.vault.cancel_deposit(&h.alice, &id);
        cost(&h.env)
    }));

    results.push(measure("withdraw (after unlock)", iterations, || {
        let h = Harness::new();
        let id = h.deposit(1_000);
        h.advance_time(3_601);
        h.env.cost_estimate().budget().reset_default();
        h.vault.withdraw(&h.alice, &id);
        cost(&h.env)
    }));

    results.push(measure("pause + unpause", iterations, || {
        let h = Harness::new();
        h.env.cost_estimate().budget().reset_default();
        h.vault.pause(&h.admin);
        h.vault.unpause(&h.admin);
        cost(&h.env)
    }));

    println!("| Operation | CPU instructions | Memory bytes | Wall time (us/op) |");
    println!("|---|---:|---:|---:|");
    let mut failed = false;
    for result in &results {
        println!(
            "| {} | {} | {} | {} |",
            result.name, result.cpu, result.memory, result.wall_micros
        );
        if result.cpu > MAX_CPU_INSTRUCTIONS || result.memory > MAX_MEMORY_BYTES {
            eprintln!(
                "FAIL {} exceeds Soroban budget ceilings (cpu {}, memory {})",
                result.name, result.cpu, result.memory
            );
            failed = true;
        }
    }
    println!("\nAveraged over {iterations} iteration(s) per operation.");
    if failed {
        std::process::exit(1);
    }
}
