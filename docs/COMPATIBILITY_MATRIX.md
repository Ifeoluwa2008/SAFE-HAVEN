# Compatibility matrix

Issue #1117. What SAFE-HAVEN is built and tested against, and where each
dimension is verified.

| Dimension | Supported | Verified by |
|---|---|---|
| Soroban SDK | 22.0.0 (workspace-pinned in `Cargo.toml`) | `cargo test -p safe-haven` in CI |
| Rust toolchain | `stable` channel, `wasm32-unknown-unknown` target (`rust-toolchain.toml`) | CI + compatibility workflow |
| Host OS (build/test) | Ubuntu, macOS | `.github/workflows/compatibility-matrix.yml` |
| Contract config: deposit limit | Default `MAX_DEPOSIT_AMOUNT` or a custom `max_deposit` at `initialize` | `compat_custom_limits_matrix` |
| Contract config: lock duration | Default `MAX_LOCK_DURATION_SECS` or a custom `max_lock_secs` at `initialize` | `compat_custom_limits_matrix` |
| Penalty parameter | `penalty_bps` in `0..=10_000` | `compat_penalty_and_renewable_percent_matrix` |
| Renewable-energy parameter | `None`, or `Some(0..=100)` | `compat_penalty_and_renewable_percent_matrix` |
| Token | Any Stellar asset contract address passed to `deposit` | load/chaos/regression tests use a freshly issued asset |

Notes:

- Windows is not in the matrix: the Soroban test host and the project's
  shell-based scripts are only exercised on Unix hosts. Adding Windows
  requires a green run of the compatibility workflow on `windows-latest`
  first, not just a matrix entry.
- The toolchain floats on `stable` (see `rust-toolchain.toml` for the
  trade-off), so a new stable release can change CI results; the
  compatibility workflow runs the load/chaos/regression/compat test
  families on each push so such a break is attributable.
- Boundary behavior (exact minimum/maximum lock, exact limits, first value
  past each bound) is pinned by the `regression_*` and `compat_*` tests in
  `contracts/safe-haven/src/load_chaos_regression_compat_tests.rs`.
