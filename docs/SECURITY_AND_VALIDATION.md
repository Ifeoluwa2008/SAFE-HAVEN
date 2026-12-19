# Security Review, Input Validation, and Key Management

This document records the security review for issues #1119 (security
review), #1120 (input validation), and #1121 (key management), and is the
specification that the documentation tests for #1118 verify against the
code. It is an internal review, not a substitute for an independent audit
before any mainnet deployment.

## Specification values verified by documentation tests

`scripts/check_documentation.py` (run in CI and via
`python3 -m unittest tests.test_documentation`) fails if any value below
drifts from the code.

| Name | Value | Meaning |
| --- | --- | --- |
| `MAX_DEPOSIT_AMOUNT` | 1000000000000000 | Largest single deposit, in token base units |
| `MAX_LOCK_DURATION_SECS` | 157788000 | Longest lock duration (5 years) |
| `MIN_LOCK_DURATION_SECS` | 60 | Shortest lock duration |
| `MAX_BATCH_SIZE` | 25 | Largest batch / page size per call |
| `MAX_PENALTY_BPS` | 10000 | Largest early-exit penalty, in basis points |
| `MAX_STRING_INPUT_BYTES` | 512 | Largest free-form string input, in bytes |
| `MAX_WHITELIST_ADDRESSES` | 25 | Largest withdrawal whitelist |
| `InvalidAmount` | 1 | Error: amount is zero or negative |
| `AmountTooLarge` | 8 | Error: amount exceeds the configured maximum |
| `InvalidPenaltyBps` | 9 | Error: penalty exceeds 10000 basis points |
| `EmptyBatch` | 39 | Error: batch input contains no entries |
| `DuplicateBatchEntry` | 40 | Error: batch input repeats an entry |
| `InputTooLong` | 41 | Error: list or string input exceeds its bound |
| `NotInitialized` | 42 | Error: contract used before `initialize` |

## Input validation (#1120)

Shared, pure validators live in `contracts/safe-haven/src/validation.rs`
and run before any storage write or token transfer:

- Amounts must be positive and within the configured maximum
  (`validate_amount`).
- Penalty must be within `0..=10000` bps; percentages within `0..=100`.
- Lock windows must be in the future and within the min/max duration;
  credential expiries must be in the future and within a bounded horizon
  (`validate_lock_window`, `validate_expiry`).
- Batches must be non-empty and within `MAX_BATCH_SIZE`; bounded lists
  (withdrawal whitelist) and free-form strings (insurance evidence) have
  explicit length caps (`validate_batch_len`, `validate_list_len`,
  `validate_string_len`).

Entry points wired to these validators in this change: `batch_deposit`
(empty batch rejected), `withdraw_batch` (empty and duplicate deposit IDs
rejected before any withdrawal), `set_withdrawal_whitelist` (length cap),
`claim_insurance` (evidence length cap and amount cap), and
`create_session_key` (see below).

## Key management (#1121)

Backend credential handling is in `services/src/key_management.rs`,
documented in [KEY_MANAGEMENT.md](./KEY_MANAGEMENT.md). It is now exported
from the services library (`safe_haven_backend::key_management`) as well as
the binary, so it can be integration-tested and reused. Hardening in this
change:

- A session key's `max_amount` must be a real, positive cap no larger than
  `MAX_DEPOSIT_AMOUNT`. Previously `0` meant "unlimited" in
  `deposit_with_session_key`, so a least-privilege delegate key could be
  minted with no spending bound. Session-key expiry is likewise bounded
  to the maximum lock horizon instead of accepting `u64::MAX`.
- `derive_password_key` rejects passwords longer than 1024 bytes and salts
  longer than 1024 bytes, so an attacker-controlled input cannot force
  unbounded Argon2id work or memory use.
- `KeyManager` rejects an empty HSM handle returned by a provider instead
  of persisting a record that points at no key.

The frontend 2FA hook (`frontend/src/hooks/use2FA.ts`) stores the TOTP
secret and backup codes in `localStorage`. That is **not** encrypted
storage, despite the previous comment claiming otherwise; the comment now
says so plainly. Any XSS in the frontend can read those values, so 2FA in
this form is a convenience lock, not a second factor against a compromised
page. Moving verification server-side (or encrypting under a user
passphrase) remains required before presenting it as account security.

## Security review findings (#1119)

Fixed in this change:

1. Session keys could be created with an unlimited (`0`) spending cap and
   an unbounded expiry. Both are now rejected at creation.
2. Empty batches succeeded as silent no-ops (`batch_deposit`,
   `withdraw_batch`); duplicate IDs in `withdraw_batch` were processed
   twice. Both are rejected up front.
3. Unbounded list/string inputs (`set_withdrawal_whitelist`,
   `claim_insurance` evidence) could bloat storage and events. Both are
   length-capped.
4. `SECURITY.md` published a placeholder `example.com` reporting address
   and linked to a stale repository owner. Reports now go through GitHub
   private vulnerability reporting for this repository; maintainers must
   confirm that feature is enabled and add a monitored address.
5. Duplicate definitions that prevented compilation were removed where the
   correct value was unambiguous: duplicate `VaultError` variants
   (`InvalidSponsorshipConfig`, `BatchSizeExceeded`), the colliding
   `NotInitialized`/`CommitAlreadyExists` discriminant (`NotInitialized`
   is now 42), duplicate constants in `constants.rs`, duplicate module
   declarations in `services/src/lib.rs`, and the missing `mod nft;` /
   `mod pq;` declarations in the contract crate root.

Still open, and blocking any claim that the contract is deployable:

1. `contract.rs` still defines several entry points twice across its
   `#[contractimpl]` blocks (for example `mev_commit`, `mev_reveal`,
   `revoke_session_key`, `deposit_with_session_key`, and the prediction
   market functions). One definition of each must be chosen deliberately;
   they are not identical, so this needs maintainer review rather than a
   mechanical delete.
2. The workspace `Cargo.lock` contains the `mockall_derive` package twice,
   which makes Cargo refuse to parse the lockfile. Regenerate it with a
   pinned toolchain and review the resulting diff.
3. Because of (1) and (2), the Rust test suites cannot run yet; the
   documentation tests and the new validators' unit tests are written but
   the contract suite must be run once the duplicates are resolved.
4. Frontend 2FA secret storage, as described above.
5. `execute_subscription` is permissionless by design (keeper pattern) and
   transfers from the depositor; it relies on the subscription terms the
   depositor signed up for. Keep that assumption explicit in any audit.

## Reporting

See [SECURITY.md](../SECURITY.md) for how to report a vulnerability
privately. Do not open a public issue for a security problem.
