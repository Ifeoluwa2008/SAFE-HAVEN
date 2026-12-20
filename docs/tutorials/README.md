# SAFE-HAVEN Tutorials — Learning Paths

Structured paths through the existing guides. Each path lists prerequisites,
the steps in order, and a checkpoint you can verify before moving on. Commands
are the repository's own `Makefile` targets; contract function signatures are
in [API Quick Reference](../API_QUICK_REFERENCE.md).

## Path 1 — First run (beginner, ~1 hour)
Prerequisites: Rust + `wasm32-unknown-unknown` target, Node.js 20+, Stellar CLI
(see [Getting Started](../../GETTING_STARTED.md) §1–2 for OS-specific setup).

1. Build the contract: `make build` → `target/wasm32-unknown-unknown/release/safe_haven.wasm`.
2. Run the unit tests (no network/wallet needed): `make test`.
3. Start the full local environment (local node + deploy + initialize + frontend):
   `make dev`, then open http://localhost:5173. Stop it with `make dev-stop`.
4. Read [API Quick Reference](../API_QUICK_REFERENCE.md) — Core Deposits and
   Read-Only Queries sections.
Checkpoint: frontend loads against your local contract ID (written to
`frontend/.env` by `make dev`) and a read-only query returns a value.

## Path 2 — Contract developer (intermediate)
1. [Architecture](../../ARCHITECTURE.md) and `contracts/safe-haven/src/lib.rs`
   module map (`contract.rs`, `storage.rs`, `types.rs`, `errors.rs`, `events.rs`).
2. [API Comprehensive](../API_COMPREHENSIVE.md) for parameters, types, error codes.
3. [API Examples](../API_EXAMPLES.md) — run one CLI deposit/withdraw example on testnet.
4. Quality gates before a PR: `make fmt-check`, `make lint`, `make test`
   (`make check` runs fmt + lint + test + audit + deny, mirroring CI).
5. [Testing Guide](../../TESTING_GUIDE.md) and [Contributing](../../CONTRIBUTING.md).
Checkpoint: you can explain the deposit → lock → withdraw lifecycle, the
penalty calculation (API Quick Reference), and add a failing-then-passing test.

## Path 3 — Frontend integrator (intermediate)
1. `cd frontend && npm install && cp .env.example .env`; set `VITE_CONTRACT_ID`,
   `VITE_NETWORK_PASSPHRASE`, `VITE_RPC_URL`, `VITE_HORIZON_URL` to one network
   (mismatched passphrase/RPC is the most common integration bug — see [FAQ](../FAQ.md)).
2. `npm run dev` → http://localhost:5173.
3. [Smart Wallet Integration Checklist](../SMART_WALLET_INTEGRATION_CHECKLIST.md),
   [User Onboarding](../USER_ONBOARDING.md).
Checkpoint: wallet connects on the same network as the contract and a simulated
read succeeds before any signing prompt.

## Path 4 — Operator / deployer (advanced)
1. [Deployment Guide](../DEPLOYMENT_GUIDE.md) end to end (local → testnet → staging → mainnet).
2. [Runbooks](../runbooks/README.md), [Incident Response](../../INCIDENT_RESPONSE.md),
   [Disaster Recovery](../../DISASTER_RECOVERY.md), [Monitoring](../../MONITORING.md).
3. [Key Management](../KEY_MANAGEMENT.md) before touching any mainnet key.
Checkpoint: you have deployed to testnet, verified the contract ID + WASM
checksum from `deployments/testnet/<timestamp>/`, and rehearsed rollback.
