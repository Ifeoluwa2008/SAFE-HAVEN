#!/usr/bin/env python3
"""Automated security-audit verification checks (issue #1112).

Static checks backing docs/SECURITY_AUDIT.md. Each check verifies a control
that must hold in the source tree; a failure means the control was removed
or weakened and needs a security review before merge. This complements, and
does not replace, `cargo audit` / `cargo deny` (dependency advisories and
licence policy) and manual review of the checklist.

Usage: python3 scripts/security_audit_check.py
Exit code 0 = all checks pass, 1 = at least one failure.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FAILURES = []
PASSES = []


def check(label, ok, detail=""):
    if ok:
        PASSES.append(label)
    else:
        FAILURES.append(f"{label} -- {detail}" if detail else label)


def read(rel):
    path = ROOT / rel
    return path.read_text(errors="ignore") if path.exists() else ""


contract = read("contracts/safe-haven/src/contract.rs")
lib_rs = read("contracts/safe-haven/src/lib.rs")
root_cargo = read("Cargo.toml")

# 1. Sensitive entrypoints authenticate their caller.
def function_bodies(source, name):
    parts = re.split(r"\n    pub fn (\w+)", source)
    return [parts[i + 1][:4000] for i in range(1, len(parts), 2) if parts[i] == name]


AUTH_ENTRYPOINTS = [
    "initialize", "deposit", "batch_deposit", "withdraw", "withdraw_batch",
    "cancel_deposit", "emergency_withdraw", "pause", "unpause",
    "activate_lockdown", "deactivate_lockdown", "transfer_admin",
    "accept_admin", "grant_permission", "revoke_permission",
    "register_staker", "withdraw_stake",
]
for name in AUTH_ENTRYPOINTS:
    bodies = function_bodies(contract, name)
    check(
        f"{name} requires caller auth",
        bool(bodies) and all("require_auth" in body for body in bodies),
        "entrypoint missing or missing require_auth",
    )

# 2. Admin-only controls verify the stored admin, not just any signer.
for name in ["pause", "unpause"]:
    bodies = function_bodies(contract, name)
    check(
        f"{name} verifies stored admin",
        bool(bodies) and all("get_admin" in body for body in bodies),
    )

# 3. Permissionless upgrade execution is gated on approval + timelock.
bodies = function_bodies(contract, "execute_upgrade")
check(
    "execute_upgrade requires approved status and timelock",
    bool(bodies)
    and all("UpgradeStatus::Approved" in b and "UPGRADE_TIMELOCK_SECS" in b for b in bodies),
)

# 4. Deposit path enforces pause, lockdown, amount and penalty bounds.
deposit = function_bodies(contract, "deposit")
check(
    "deposit enforces pause/lockdown/amount/penalty guards",
    bool(deposit)
    and all(
        guard in deposit[0]
        for guard in ["is_paused", "is_emergency_lockdown", "InvalidAmount", "InvalidPenaltyBps"]
    ),
)

# 5. Arithmetic safety: clippy deny + release overflow checks.
check(
    "arithmetic_side_effects denied in contract crate",
    "deny(clippy::arithmetic_side_effects)" in lib_rs,
)
check(
    "release profile keeps overflow-checks",
    bool(re.search(r"\[profile\.release\][^\[]*overflow-checks\s*=\s*true", root_cargo, re.S)),
)

# 6. No hardcoded secrets in contract/service source.
secret_pattern = re.compile(
    r"(?i)(secret_key|private_key|api_key|password)\s*[:=]\s*\"[^\"]{8,}\""
)
offenders = []
for base in ["contracts/safe-haven/src", "services/src"]:
    for path in (ROOT / base).rglob("*.rs"):
        if "test" in path.name:
            continue
        for match in secret_pattern.finditer(path.read_text(errors="ignore")):
            offenders.append(f"{path.relative_to(ROOT)}: {match.group(0)[:40]}")
check("no hardcoded secrets in source", not offenders, "; ".join(offenders[:5]))

# 7. Dependency policy artifacts exist for cargo audit / cargo deny.
check("Cargo.lock committed", (ROOT / "Cargo.lock").exists())
check("deny.toml present", (ROOT / "deny.toml").exists())

# 8. Emergency withdrawal is capped per ledger.
check(
    "emergency withdrawal per-ledger cap referenced",
    "MAX_EMERGENCY_WITHDRAWAL_PER_LEDGER" in contract
    or "EmergencyWithdrawalLimitExceeded" in contract,
)

for label in PASSES:
    print(f"ok   {label}")
for failure in FAILURES:
    print(f"FAIL {failure}", file=sys.stderr)
if FAILURES:
    print(f"\n{len(FAILURES)} security audit check(s) failed", file=sys.stderr)
    sys.exit(1)
print(f"\nAll {len(PASSES)} security audit checks passed.")
