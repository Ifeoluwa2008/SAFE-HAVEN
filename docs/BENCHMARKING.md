# Benchmarking Suite

Issue #1111: track gas/resource costs and backend performance so regressions
are visible before they reach mainnet.

## Contract benchmarks (Soroban resource cost)

```bash
cargo bench -p safe-haven --bench contract_bench          # 10 iterations/op
cargo bench -p safe-haven --bench contract_bench -- 50    # 50 iterations/op
```

`contracts/safe-haven/benches/contract_bench.rs` measures, on a fresh
environment per iteration with the budget reset immediately before the call:

| Operation | Why it matters |
|---|---|
| `deposit` | Hot path; first deposit for a depositor |
| `deposit` (10th) | Cost growth as a depositor accumulates entries |
| `get_vault` | Read path used by wallets/indexers |
| `get_deposit_ids` (10 deposits) | List growth cost |
| `cancel_deposit` (10% penalty) | Penalty split + two token transfers |
| `withdraw` (after unlock) | Payout path |
| `pause + unpause` | Admin incident-response path |

Output is a Markdown table of average CPU instructions, memory bytes (the
inputs to Soroban transaction fees), and wall time. The process exits
non-zero if any operation exceeds the Soroban per-transaction budget
ceilings (100M CPU instructions / 100M memory bytes), so it can gate CI.

## Backend benchmarks

```bash
cargo bench -p safe-haven-backend --bench rate_limit_bench
```

`services/benches/rate_limit_bench.rs` measures `RateLimiter::check_limit`
throughput for distinct IPs, a single hot IP, and the whitelisted-loopback
bypass, exiting non-zero below a conservative 10k ops/sec floor.

## Recording a baseline

1. Run both suites on a quiet machine and paste the tables into the PR.
2. Update `perf/baseline.json` thresholds only with the measured numbers and
   the commit they were measured at; never edit the baseline to make a
   regression pass.
3. A change that raises CPU/memory cost for `deposit` or `withdraw` by more
   than 10% needs an explicit justification in the PR description.

## CI

The `benchmarks` CI job compiles both suites (`cargo bench --no-run`) so they
cannot rot, and runs the contract suite with a small iteration count.
