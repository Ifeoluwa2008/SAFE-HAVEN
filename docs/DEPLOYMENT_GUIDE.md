# SAFE-HAVEN Deployment Guide — All Scenarios

Soroban contracts are immutable: every deploy creates a new contract ID, and
"rollback" means redeploying a retained previous WASM as a new contract and
repointing the frontend. Plan every scenario around that.

## Scenario matrix
| Scenario | Command | Network / funds | Frontend config |
|---|---|---|---|
| Local dev | `make dev` / `make dev-stop` | Local standalone node, auto-funded identity | Written to `frontend/.env` automatically |
| Testnet | `make deploy-testnet` (`scripts/deploy_testnet.sh`) | Testnet, faucet-funded deployer | `VITE_CONTRACT_ID` + testnet passphrase/RPC/Horizon |
| Staging | `scripts/deploy_staging.sh` | See [Staging Deployment](STAGING_DEPLOYMENT.md) | Staging env, never mainnet keys |
| Mainnet | `make deploy-mainnet` (`scripts/deploy_mainnet.sh`) | **Pre-funded deployer required; no mainnet faucet** | Mainnet passphrase/RPC/Horizon |
| Rollback | `make rollback NETWORK=<net> ARTIFACT_DIR=deployments/<net>/<timestamp>` | Same network as artifact | Update `VITE_CONTRACT_ID` after verification |
| Frontend only | `cd frontend && npm install && npm run dev` (dev) / your static host (prod) | — | `.env` from `frontend/.env.example` |

## Before any deploy
1. `make check` (fmt-check, clippy `-D warnings`, tests, `cargo audit`, `cargo deny check`).
2. `make optimize` and `make check-wasm-size` (optimized WASM limit, default 64 KiB).
3. `scripts/pre_deploy_check.sh` where applicable.
4. Confirm the deployer identity and network passphrase match the target —
   a testnet contract ID with a mainnet passphrase (or vice versa) fails
   simulation and looks like a contract bug.
5. Secrets: pass `SOROBAN_SECRET_KEY` via environment/secret manager only.
   Never commit it, never paste it into issues/PRs/logs. See [Key Management](KEY_MANAGEMENT.md).

## Testnet
```bash
export SOROBAN_SECRET_KEY=S...   # testnet deployer secret, from your secret store
make deploy-testnet
```
Artifacts (raw + optimized WASM, contract ID, manifest, checksum) land in
`deployments/testnet/<timestamp>/`; `deploy_testnet.log` is updated for CI.
Initialize/admin steps and verification queries: [API Quick Reference](API_QUICK_REFERENCE.md)
(First-Time Setup and Production Deployment checklists).

## Mainnet
```bash
export SOROBAN_SECRET_KEY=S...   # pre-funded mainnet deployer
make deploy-mainnet
```
Additional gates: completed testnet rehearsal of the exact WASM checksum,
[Rollout Checklist](../ROLLOUT_CHECKLIST.md), admin handoff plan, monitoring
alerts live ([Monitoring](../MONITORING.md)), and a named rollback artifact.

## Verify every deploy
- Contract ID recorded from the artifact manifest (not from terminal scrollback).
- WASM checksum matches the reviewed build.
- Read-only query (e.g. admin/config getter) succeeds against the new ID.
- Frontend `VITE_CONTRACT_ID`, passphrase, RPC, and Horizon all point at the
  same network; explorer link resolves.
- Previous contract ID + artifact dir recorded for rollback.

## Rollback
```bash
make rollback NETWORK=testnet ARTIFACT_DIR=deployments/testnet/<timestamp>
```
Redeploys the retained immutable WASM as a new contract ID. Verify as above,
then update the frontend contract ID. State does **not** move automatically —
follow [Legacy Contract Migration](LEGACY_CONTRACT_MIGRATION.md) /
[Contract Upgrade & Migration Playbook](CONTRACT_UPGRADE_AND_MIGRATION_PLAYBOOK.md)
if user state must migrate. See also [Disaster Recovery](../DISASTER_RECOVERY.md).
