//! Privacy-preserving analytics (Issue #1126).
//!
//! Monitoring that cannot identify a user, by construction:
//!
//! * **No identifiers are accepted.** [`PrivacyAnalytics::record`] takes a
//!   coarse category, a timestamp and a bounded value — there is no user
//!   id, address or session parameter to leak or retain.
//! * **Time bucketing.** Events are folded into fixed-width time buckets
//!   at record time; exact event times are never stored.
//! * **k-anonymity suppression.** A `(category, bucket)` cell is only
//!   reported once at least `k_threshold` events contributed to it, so a
//!   lone user's activity can never appear in a report.
//! * **Differential privacy.** Reported counts and sums carry Laplace
//!   noise calibrated to the per-query epsilon, and every report spends
//!   from a finite epsilon budget.  Once the budget is exhausted reports
//!   are refused instead of quietly weakening the guarantee.
//! * **Value clamping.** Values are clamped to `[0, max_value]` at record
//!   time, which bounds the sensitivity of the sum query (one event can
//!   move a sum by at most `max_value`) and therefore its noise scale.
//! * **Retention.** [`PrivacyAnalytics::prune_before`] drops old buckets.

use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub enum PrivacyError {
    /// The epsilon budget cannot cover this report.
    BudgetExhausted { remaining: f64, requested: f64 },
    /// Epsilon must be positive and finite.
    InvalidEpsilon,
}

impl std::fmt::Display for PrivacyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PrivacyError::BudgetExhausted { remaining, requested } => write!(
                f,
                "privacy budget exhausted: {remaining} epsilon remaining, {requested} requested"
            ),
            PrivacyError::InvalidEpsilon => write!(f, "epsilon must be positive and finite"),
        }
    }
}

impl std::error::Error for PrivacyError {}

/// One reported cell.  Counts/sums are noisy estimates, never exact.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Aggregate {
    pub category: String,
    pub bucket_start: u64,
    pub noisy_count: f64,
    pub noisy_sum: f64,
}

#[derive(Debug, Default, Clone, Copy)]
struct Cell {
    count: u64,
    sum: f64,
}

/// Deterministic xorshift64* RNG.  Seeded explicitly so reports are
/// reproducible in tests; production callers should seed from OS entropy.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in (-0.5, 0.5), excluding the endpoints so the Laplace
    /// inverse CDF never sees log(0).
    fn next_unit_open(&mut self) -> f64 {
        let bits = self.next_u64() >> 11; // 53 bits
        let u = bits as f64 / (1u64 << 53) as f64; // [0, 1)
        u - 0.5 + f64::EPSILON
    }

    /// Laplace(0, scale) sample via the inverse CDF.
    fn laplace(&mut self, scale: f64) -> f64 {
        let u = self.next_unit_open();
        if u < 0.0 {
            scale * (1.0 + 2.0 * u).ln()
        } else {
            -scale * (1.0 - 2.0 * u).ln()
        }
    }
}

pub struct PrivacyAnalytics {
    k_threshold: u64,
    bucket_secs: u64,
    max_value: f64,
    epsilon_budget: f64,
    epsilon_spent: f64,
    cells: HashMap<(String, u64), Cell>,
    rng: Rng,
}

impl PrivacyAnalytics {
    /// `seed` must be non-zero.  Typical values: `k_threshold = 25`,
    /// `bucket_secs = 3600`, `epsilon_budget = 1.0` per reporting window.
    pub fn new(
        k_threshold: u64,
        bucket_secs: u64,
        max_value: f64,
        epsilon_budget: f64,
        seed: u64,
    ) -> Self {
        assert!(k_threshold > 0, "k_threshold must be positive");
        assert!(bucket_secs > 0, "bucket_secs must be positive");
        assert!(max_value > 0.0 && max_value.is_finite());
        assert!(epsilon_budget > 0.0 && epsilon_budget.is_finite());
        assert!(seed != 0, "seed must be non-zero");
        Self {
            k_threshold,
            bucket_secs,
            max_value,
            epsilon_budget,
            epsilon_spent: 0.0,
            cells: HashMap::new(),
            rng: Rng(seed),
        }
    }

    /// Record one event.  Deliberately takes no identifier of any kind.
    pub fn record(&mut self, category: &str, timestamp: u64, value: f64) {
        let bucket_start = timestamp - (timestamp % self.bucket_secs);
        let clamped = if value.is_finite() {
            value.clamp(0.0, self.max_value)
        } else {
            0.0
        };
        let cell = self
            .cells
            .entry((category.to_string(), bucket_start))
            .or_default();
        cell.count += 1;
        cell.sum += clamped;
    }

    pub fn epsilon_remaining(&self) -> f64 {
        (self.epsilon_budget - self.epsilon_spent).max(0.0)
    }

    /// Produce a differentially-private report, spending `epsilon` of the
    /// budget.  Cells below the k threshold are suppressed entirely.
    pub fn report(&mut self, epsilon: f64) -> Result<Vec<Aggregate>, PrivacyError> {
        if !(epsilon > 0.0 && epsilon.is_finite()) {
            return Err(PrivacyError::InvalidEpsilon);
        }
        if epsilon > self.epsilon_remaining() {
            return Err(PrivacyError::BudgetExhausted {
                remaining: self.epsilon_remaining(),
                requested: epsilon,
            });
        }
        self.epsilon_spent += epsilon;

        // Split epsilon between the count and sum queries (basic composition).
        let count_scale = 1.0 / (epsilon / 2.0);
        let sum_scale = self.max_value / (epsilon / 2.0);

        let mut keys: Vec<&(String, u64)> = self.cells.keys().collect();
        keys.sort();
        let mut out = Vec::new();
        for key in keys {
            let cell = self.cells[key];
            if cell.count < self.k_threshold {
                continue; // k-anonymity suppression
            }
            out.push(Aggregate {
                category: key.0.clone(),
                bucket_start: key.1,
                noisy_count: (cell.count as f64 + self.rng.laplace(count_scale)).max(0.0),
                noisy_sum: (cell.sum + self.rng.laplace(sum_scale)).max(0.0),
            });
        }
        Ok(out)
    }

    /// Drop every bucket that starts before `cutoff` (retention policy).
    pub fn prune_before(&mut self, cutoff: u64) {
        self.cells.retain(|(_, bucket), _| *bucket >= cutoff);
    }

    /// Number of stored cells (diagnostics; cells are aggregates, not users).
    pub fn cell_count(&self) -> usize {
        self.cells.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analytics() -> PrivacyAnalytics {
        PrivacyAnalytics::new(3, 3600, 100.0, 1.0, 0x1234_5678_9abc_def1)
    }

    #[test]
    fn small_cells_are_suppressed() {
        let mut a = analytics();
        a.record("deposit", 100, 10.0);
        a.record("deposit", 200, 10.0); // only 2 < k=3
        for i in 0..5 {
            a.record("withdraw", 100 + i, 10.0);
        }
        let report = a.report(0.5).unwrap();
        assert_eq!(report.len(), 1);
        assert_eq!(report[0].category, "withdraw");
    }

    #[test]
    fn events_are_bucketed_and_values_clamped() {
        let mut a = analytics();
        for ts in [0u64, 1800, 3599] {
            a.record("deposit", ts, 10_000.0); // clamped to max_value=100
        }
        a.record("deposit", 3600, 5.0);
        assert_eq!(a.cell_count(), 2);
        let report = a.report(1.0).unwrap();
        assert_eq!(report.len(), 1);
        assert_eq!(report[0].bucket_start, 0);
        // True sum is 300; Laplace noise at this epsilon is far smaller
        // than the 29_700 an unclamped sum would have produced.
        assert!(report[0].noisy_sum < 1_000.0, "{}", report[0].noisy_sum);
    }

    #[test]
    fn epsilon_budget_is_enforced() {
        let mut a = analytics();
        for i in 0..3 {
            a.record("deposit", i, 1.0);
        }
        assert!(a.report(0.6).is_ok());
        assert!((a.epsilon_remaining() - 0.4).abs() < 1e-9);
        assert_eq!(
            a.report(0.6),
            Err(PrivacyError::BudgetExhausted {
                remaining: 0.4,
                requested: 0.6
            })
        );
        assert_eq!(a.report(0.0), Err(PrivacyError::InvalidEpsilon));
        assert_eq!(a.report(f64::NAN), Err(PrivacyError::InvalidEpsilon));
    }

    #[test]
    fn noise_is_deterministic_for_a_seed() {
        let build = || {
            let mut a = analytics();
            for i in 0..10 {
                a.record("deposit", i, 10.0);
            }
            a.report(0.5).unwrap()
        };
        assert_eq!(build(), build());
    }

    #[test]
    fn prune_before_drops_old_buckets() {
        let mut a = analytics();
        a.record("deposit", 0, 1.0);
        a.record("deposit", 7200, 1.0);
        a.prune_before(3600);
        assert_eq!(a.cell_count(), 1);
    }
}
