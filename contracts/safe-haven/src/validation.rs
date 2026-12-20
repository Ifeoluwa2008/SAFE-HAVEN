//! Shared input-validation helpers for contract entry points (issue #1120).
//!
//! Every helper is pure, allocation-free, and validates *before* any storage
//! write or token transfer in the caller, so a rejected input can never leave
//! partial state behind. Bounds are passed in by the caller so runtime
//! configuration (for example an admin-set `max_deposit`) stays authoritative
//! instead of being duplicated here.

use crate::errors::VaultError;

/// Maximum accepted length, in bytes, for free-form string inputs such as an
/// insurance-claim evidence reference. Unbounded strings let a caller bloat
/// contract storage and event payloads at other users' expense.
pub const MAX_STRING_INPUT_BYTES: u32 = 512;

/// Maximum number of addresses accepted in a withdrawal whitelist. Matches
/// `MAX_BATCH_SIZE` so whitelist checks stay within the same per-call budget
/// as the batch entry points.
pub const MAX_WHITELIST_ADDRESSES: u32 = 25;

/// Basis points in 100%.
pub const MAX_PENALTY_BPS: u32 = 10_000;

/// A deposit-like amount must be strictly positive and no larger than `max`.
pub fn validate_amount(amount: i128, max: i128) -> Result<(), VaultError> {
    if amount <= 0 {
        return Err(VaultError::InvalidAmount);
    }
    if amount > max {
        return Err(VaultError::AmountTooLarge);
    }
    Ok(())
}

/// A session-key spending cap must be a real cap: strictly positive and no
/// larger than the protocol deposit maximum. A cap of `0` previously meant
/// "unlimited" in `deposit_with_session_key`, which silently turned a
/// least-privilege delegate key into an unbounded one.
pub fn validate_session_key_cap(max_amount: i128, protocol_max: i128) -> Result<(), VaultError> {
    validate_amount(max_amount, protocol_max)
}

/// Penalty must be within `0..=10_000` basis points.
pub fn validate_penalty_bps(penalty_bps: u32) -> Result<(), VaultError> {
    if penalty_bps > MAX_PENALTY_BPS {
        return Err(VaultError::InvalidPenaltyBps);
    }
    Ok(())
}

/// A percentage must be within `0..=100`.
pub fn validate_percent(percent: u32) -> Result<(), VaultError> {
    if percent > 100 {
        return Err(VaultError::InvalidRenewableEnergyPercent);
    }
    Ok(())
}

/// `unlock_time` must be in the future and the resulting lock duration must
/// lie within `min_duration..=max_duration` seconds. Returns the duration.
pub fn validate_lock_window(
    now: u64,
    unlock_time: u64,
    min_duration: u64,
    max_duration: u64,
) -> Result<u64, VaultError> {
    if unlock_time <= now {
        return Err(VaultError::UnlockTimeNotInFuture);
    }
    let duration = unlock_time.saturating_sub(now);
    if duration > max_duration {
        return Err(VaultError::LockDurationTooLong);
    }
    if duration < min_duration {
        return Err(VaultError::LockDurationTooShort);
    }
    Ok(duration)
}

/// An expiry timestamp (for example a session key's) must be in the future
/// and no further out than `max_horizon` seconds, so a credential cannot be
/// minted with an effectively permanent lifetime.
pub fn validate_expiry(now: u64, expires_at: u64, max_horizon: u64) -> Result<(), VaultError> {
    if expires_at <= now {
        return Err(VaultError::UnlockTimeNotInFuture);
    }
    if expires_at.saturating_sub(now) > max_horizon {
        return Err(VaultError::LockDurationTooLong);
    }
    Ok(())
}

/// A batch must contain at least one entry and at most `max` entries. Empty
/// batches previously succeeded as silent no-ops, which masks caller bugs
/// and wastes a signed transaction.
pub fn validate_batch_len(len: u32, max: u32) -> Result<(), VaultError> {
    if len == 0 {
        return Err(VaultError::EmptyBatch);
    }
    if len > max {
        return Err(VaultError::BatchSizeExceeded);
    }
    Ok(())
}

/// A bounded list input (for example a withdrawal whitelist) may be empty —
/// empty has a documented meaning there — but must not exceed `max` entries.
pub fn validate_list_len(len: u32, max: u32) -> Result<(), VaultError> {
    if len > max {
        return Err(VaultError::InputTooLong);
    }
    Ok(())
}

/// A free-form string input must be non-empty (after the caller has decided
/// emptiness is meaningless) and within [`MAX_STRING_INPUT_BYTES`].
pub fn validate_string_len(len: u32) -> Result<(), VaultError> {
    if len == 0 || len > MAX_STRING_INPUT_BYTES {
        return Err(VaultError::InputTooLong);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amount_must_be_positive_and_bounded() {
        assert_eq!(validate_amount(0, 100), Err(VaultError::InvalidAmount));
        assert_eq!(validate_amount(-1, 100), Err(VaultError::InvalidAmount));
        assert_eq!(validate_amount(101, 100), Err(VaultError::AmountTooLarge));
        assert_eq!(validate_amount(1, 100), Ok(()));
        assert_eq!(validate_amount(100, 100), Ok(()));
    }

    #[test]
    fn session_key_cap_zero_is_not_unlimited() {
        assert_eq!(
            validate_session_key_cap(0, 1_000),
            Err(VaultError::InvalidAmount)
        );
        assert_eq!(
            validate_session_key_cap(1_001, 1_000),
            Err(VaultError::AmountTooLarge)
        );
        assert_eq!(validate_session_key_cap(1_000, 1_000), Ok(()));
    }

    #[test]
    fn penalty_and_percent_bounds() {
        assert_eq!(validate_penalty_bps(10_000), Ok(()));
        assert_eq!(
            validate_penalty_bps(10_001),
            Err(VaultError::InvalidPenaltyBps)
        );
        assert_eq!(validate_percent(100), Ok(()));
        assert_eq!(
            validate_percent(101),
            Err(VaultError::InvalidRenewableEnergyPercent)
        );
    }

    #[test]
    fn lock_window_bounds() {
        assert_eq!(
            validate_lock_window(1_000, 1_000, 60, 3_600),
            Err(VaultError::UnlockTimeNotInFuture)
        );
        assert_eq!(
            validate_lock_window(1_000, 1_059, 60, 3_600),
            Err(VaultError::LockDurationTooShort)
        );
        assert_eq!(
            validate_lock_window(1_000, 4_601, 60, 3_600),
            Err(VaultError::LockDurationTooLong)
        );
        assert_eq!(validate_lock_window(1_000, 1_060, 60, 3_600), Ok(60));
        assert_eq!(validate_lock_window(1_000, 4_600, 60, 3_600), Ok(3_600));
    }

    #[test]
    fn expiry_must_be_future_and_bounded() {
        assert_eq!(
            validate_expiry(1_000, 1_000, 3_600),
            Err(VaultError::UnlockTimeNotInFuture)
        );
        assert_eq!(
            validate_expiry(1_000, u64::MAX, 3_600),
            Err(VaultError::LockDurationTooLong)
        );
        assert_eq!(validate_expiry(1_000, 4_600, 3_600), Ok(()));
    }

    #[test]
    fn batch_and_list_lengths() {
        assert_eq!(validate_batch_len(0, 25), Err(VaultError::EmptyBatch));
        assert_eq!(
            validate_batch_len(26, 25),
            Err(VaultError::BatchSizeExceeded)
        );
        assert_eq!(validate_batch_len(25, 25), Ok(()));
        assert_eq!(validate_list_len(0, MAX_WHITELIST_ADDRESSES), Ok(()));
        assert_eq!(
            validate_list_len(26, MAX_WHITELIST_ADDRESSES),
            Err(VaultError::InputTooLong)
        );
    }

    #[test]
    fn string_length_bounds() {
        assert_eq!(validate_string_len(0), Err(VaultError::InputTooLong));
        assert_eq!(validate_string_len(MAX_STRING_INPUT_BYTES), Ok(()));
        assert_eq!(
            validate_string_len(MAX_STRING_INPUT_BYTES + 1),
            Err(VaultError::InputTooLong)
        );
    }
}
