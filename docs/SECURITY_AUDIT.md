# Security Audit — Verification Checklist

Issue #1112. This checklist is the audit surface for SAFE-HAVEN: every item
names the control, where it lives, and how to verify it. Automated items run
in CI via `scripts/security_audit_check.py` (job `security-checklist`) plus
the existing `cargo audit` and `cargo-deny` jobs. Manual items must be
re-reviewed whenever the named code changes; a checked box without a fresh
verification is not evidence.

## Automated (CI-gated)

Run locally: `python3 scripts/security_audit_check.py`

- [ ] Sensitive entrypoints (`initialize`, `deposit`, `batch_deposit`,
      `withdraw`, `withdraw_batch`, `cancel_deposit`, `emergency_withdraw`,
      `pause`/`unpause`, lockdown, admin transfer, permissions, staking)
      call `require_auth` on the acting address.
- [ ] `pause`/`unpause` verify the caller is the *stored* admin, not merely
      any signer.
- [ ] `execute_upgrade` (permissionless by design) requires an `Approved`
      proposal and an elapsed `UPGRADE_TIMELOCK_SECS` timelock.
- [ ] `deposit` enforces pause, emergency-lockdown, positive-amount, and
      penalty-bps bounds before moving tokens.
- [ ] `#![deny(clippy::arithmetic_side_effects)]` in the contract crate and
      `overflow-checks = true` in the release profile.
- [ ] No hardcoded secrets in contract/service source.
- [ ] `Cargo.lock` committed and `deny.toml` present; `cargo audit` and
      `cargo-deny` CI jobs green.
- [ ] Emergency withdrawal per-ledger cap is enforced
      (`MAX_EMERGENCY_WITHDRAWAL_PER_LEDGER`).

## Manual review

### Authorization & admin
- [ ] Two-step admin transfer: propose → accept by the pending admin only;
      cancel and renounce paths cannot strand the contract without an admin
      unintentionally.
- [ ] Permission grants (`grant_permission`/`revoke_permission`) are
      admin-only and cannot escalate a depositor beyond deposit/withdraw.
- [ ] Session keys: expiry, per-key amount limits, and revocation are
      checked on every delegated deposit; a revoked key cannot be replayed.
- [ ] Quantum-safe key registration binds the key to the registering account.

### Funds safety
- [ ] Token conservation: contract balance always equals live deposit
      entries plus rewards pool plus insurance pool (covered by
      `state_verification_tests.rs` for the core paths).
- [ ] Cancel penalty split (fee recipient / stakers) rounds in the
      protocol's favour and never exceeds the deposit amount.
- [ ] Withdrawal whitelist, when set, is enforced on `withdraw_to` and
      batch withdrawals, and cleared when the deposit closes.
- [ ] Flash-borrow cannot be re-entered and repayment includes the fee
      before the loan is marked repaid.
- [ ] Strict token allowlist mode rejects unvetted tokens on every deposit
      entrypoint (single, batch, multi-token, session-key, quantum-safe).

### State & storage
- [ ] Re-initialization is impossible (`AlreadyInitialized` guard) and
      migration is idempotent with a recorded storage version.
- [ ] TTL bumps cover the maximum lock duration so entries cannot expire
      while funds are locked.
- [ ] Deposit IDs are never reused for a different entry of the same
      depositor.

### Upgrades & governance
- [ ] Upgrade proposals require the configured approval threshold; veto
      window and timelock cannot be bypassed by re-proposing.
- [ ] Governance pause proposals cannot execute without quorum.

### Backend services
- [ ] Rate limiter: whitelist cannot be spoofed via `X-Forwarded-For` from
      untrusted peers; blacklist CIDR matching covers the full range.
- [ ] DDoS middleware fails closed (429) on limit violations and does not
      log secrets or full authorization headers.
- [ ] Key management: keys are zeroized on drop and never serialized into
      logs, metrics, or error responses.

## Process

1. Any PR touching `contracts/safe-haven/src/contract.rs`, `storage.rs`, or
   `services/src/middleware.rs` must state which checklist items were
   re-verified.
2. A failing automated check blocks merge until the control is restored or
   the checklist is updated with a reviewed justification.
3. Dependency advisories (`cargo audit`) are triaged within one week;
   critical advisories block release.
