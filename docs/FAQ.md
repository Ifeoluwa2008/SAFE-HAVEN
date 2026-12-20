# SAFE-HAVEN FAQ — Troubleshooting Knowledge Base

## Getting started
**What do I need installed?** Rust with the `wasm32-unknown-unknown` target,
Node.js 20+, and the Stellar CLI — OS-specific steps in
[Getting Started](../GETTING_STARTED.md). `make install-tools` adds cargo-watch,
soroban-cli, cargo-audit, and cargo-deny.

**Fastest way to see it running?** `make dev` (local node + deploy + initialize
+ frontend at http://localhost:5173); `make dev-stop` stops the local node.
Learning paths: [Tutorials](tutorials/README.md).

**How do I run tests?** `make test` (unit tests, no network or wallet).
`make check` mirrors CI: fmt-check, clippy, tests, audit, deny.

## Deployment
**Testnet vs mainnet deploy?** `make deploy-testnet` vs `make deploy-mainnet`,
both taking `SOROBAN_SECRET_KEY` from the environment. Mainnet deployer must
already be funded — there is no mainnet faucet. Full matrix:
[Deployment Guide](DEPLOYMENT_GUIDE.md).

**Can I upgrade a deployed contract in place?** No — Soroban contracts are
immutable. Deploy a new contract ID and migrate state if needed
([Migration Playbook](CONTRACT_UPGRADE_AND_MIGRATION_PLAYBOOK.md)); rollback
redeploys a retained WASM artifact as a new ID.

**Where are deploy artifacts?** `deployments/<network>/<timestamp>/` (WASM,
contract ID, manifest, checksum), plus `deploy_<network>.log`.

## Troubleshooting
| Symptom | Likely cause | Fix |
|---|---|---|
| Simulation/read fails, wallet connected | Network mismatch in `frontend/.env` | `VITE_CONTRACT_ID`, passphrase, RPC, Horizon must all be one network |
| Contract not found | Wrong network or stale contract ID after redeploy | Use the ID from the latest artifact manifest; check explorer |
| Deploy fails: insufficient funds | Unfunded deployer (mainnet has no faucet) | Fund deployer, redeploy; see runbook §2 |
| WASM size error | Optimized WASM over limit (default 64 KiB) | `make optimize`, `make check-wasm-size`; shrink before raising limit |
| Frontend shows old contract | Cached env/build after redeploy | Update `VITE_CONTRACT_ID`, rebuild/restart frontend |
| Tests fail locally but not CI (or reverse) | Toolchain drift | Use `rust-toolchain.toml` version; `make fmt-check` + `make lint` |
| Secret key in a log/issue | Accidental paste | Rotate immediately per [Key Management](KEY_MANAGEMENT.md); treat as compromised |

More procedures: [Runbooks](runbooks/README.md). Contract errors and codes:
[API Quick Reference](API_QUICK_REFERENCE.md#error-codes-most-common).
Security questions: [SECURITY.md](../SECURITY.md). Support/version policy:
[SUPPORT.md](../SUPPORT.md).
