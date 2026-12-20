# SAFE-HAVEN Runbooks — Operational Procedures

Use with [Incident Response](../../INCIDENT_RESPONSE.md) (severity, comms) and
[Disaster Recovery](../../DISASTER_RECOVERY.md). Rule for every runbook:
stabilize first, preserve evidence (tx hashes, contract IDs, timestamps,
artifact dirs), never paste secret keys into tickets or chat.

## 1. Frontend cannot reach contract / simulation fails
Symptoms: wallet connects but reads fail; "contract not found"; passphrase errors.
1. Check `frontend/.env`: `VITE_CONTRACT_ID`, `VITE_NETWORK_PASSPHRASE`,
   `VITE_RPC_URL`, `VITE_HORIZON_URL` must all be the same network.
2. Verify the contract ID exists on that network's explorer (`VITE_EXPLORER_URL`).
3. Check RPC/Horizon health; retry with the alternate endpoint if configured.
4. Confirm the deployed WASM checksum vs `deployments/<network>/<timestamp>/`.
Escalate if the contract ID is correct but state reads return errors — possible
storage/TTL issue; see [Monitoring](../../MONITORING.md) storage section.

## 2. Deploy failed mid-way
1. Do not rerun blindly: check `deploy_<network>.log` and the newest
   `deployments/<network>/<timestamp>/` manifest — a contract may already exist.
2. If a contract ID was created but initialization did not complete, either
   finish initialization against that ID (API Quick Reference, First-Time
   Setup) or abandon it and redeploy; record which, and why.
3. Deployer out of funds (mainnet has no faucet): fund, then redeploy.
4. WASM too large: `make optimize`, `make check-wasm-size`; do not raise the
   limit without review.

## 3. Suspected admin-key compromise
1. Treat as severity-1: follow [Incident Response](../../INCIDENT_RESPONSE.md)
   and [Key Management](../KEY_MANAGEMENT.md) rotation procedure immediately.
2. Pause affected operations if the contract supports it (admin operations in
   [API Quick Reference](../API_QUICK_REFERENCE.md)); announce via status channels.
3. Deploy a fresh contract from a clean deployer, migrate per
   [Legacy Contract Migration](../LEGACY_CONTRACT_MIGRATION.md), repoint frontend.
4. Post-incident review before closing.

## 4. Bad release / rollback
Follow [Deployment Guide](../DEPLOYMENT_GUIDE.md#rollback): redeploy the retained
artifact, verify read-only queries, update `VITE_CONTRACT_ID`, announce the new
contract ID. Remember state does not move automatically.

## 5. Backup & restore check
`make backup` (`scripts/backup_contract.sh`, requires backup env vars).
Verify the backup artifact exists and is readable; a backup never restored in
rehearsal is not a backup — schedule restore drills per
[Disaster Recovery](../../DISASTER_RECOVERY.md).

## 6. Routine operations checklist
- Weekly: CI green on `main`, dependency audit (`make audit`, `make deny`),
  monitoring alerts reviewed, testnet deploy of current `main`.
- Per release: [Rollout Checklist](../ROLLOUT_CHECKLIST.md), changelog updated,
  artifact + checksum recorded, rollback target named.
- Per incident: timeline, impact, root cause, follow-ups filed as issues.
