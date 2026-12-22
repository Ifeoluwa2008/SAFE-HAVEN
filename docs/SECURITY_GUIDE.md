# SAFE-HAVEN Security Guide

This guide covers secure development and deployment practices for SAFE-HAVEN.
It complements the vulnerability-reporting process in [SECURITY.md](../SECURITY.md),
the operational [incident response runbook](../INCIDENT_RESPONSE.md), and
[key-management guidance](KEY_MANAGEMENT.md).

## Contributors

- Keep changes narrowly scoped and review authorization, input validation,
  arithmetic bounds, state transitions, and error paths for contract changes.
- Add regression tests for security-sensitive behavior. For contract changes,
  include boundary cases and test failure behavior as well as success.
- Run the repository checks before opening a pull request:

  ```bash
  cargo fmt --all -- --check
  cargo test --features testutils
  cargo audit
  cargo deny check
  ```

- Do not place private keys, tokens, customer data, or production endpoints in
  source, test fixtures, screenshots, issue comments, or CI output.
- Treat user-controlled input and forwarding headers as untrusted. Only honor
  proxy headers when a trusted proxy strips and sets them.
- Do not add a dependency without reviewing its maintenance status, license,
  transitive dependency changes, and security advisories.

## Secrets and signing keys

- Use separate identities for local development, testnet, staging, and mainnet.
- Inject secrets from an approved secret manager or protected CI environment.
  Never commit secrets or pass them in command-line arguments that are recorded
  in shell history.
- Use hardware-backed or managed signing for production keys where supported;
  limit permissions and balances, rotate credentials on suspected exposure, and
  record key ownership and recovery procedures.
- A frontend `VITE_*` setting is public after bundling. It must never contain a
  secret or signing key.
- Use short-lived workload identity for cloud services. Kubernetes workloads
  should not receive static AWS access keys; the backup job uses EKS IRSA.

## CI/CD and releases

- Keep workflow permissions minimal. Pull-request jobs should be read-only and
  must not receive deployment secrets.
- Publish immutable container tags (the CI workflow uses the commit SHA). Review
  the image digest and the source commit before promoting an image.
- Protect deployment environments with required reviewers and restrict
  production credentials to approved release workflows.
- Build and test the exact reviewed source revision. Do not treat a successful
  image build as a substitute for application and contract tests.
- For Soroban releases, verify the WASM checksum and network passphrase, rehearse
  on testnet, and retain the prior WASM artifact. Contracts are immutable;
  rollback requires deploying a retained artifact as a new contract.

## Kubernetes operations

- Keep API workers in private subnets and restrict the EKS control-plane CIDRs to
  operator networks. Apply only reviewed Terraform plans.
- Use least-privilege Kubernetes service accounts, non-root containers,
  read-only root filesystems, dropped Linux capabilities, resource limits, and
  readiness/liveness probes.
- Keep the API hostname, TLS certificate, image tags, and backup settings
  environment-specific. Do not use example hostnames or placeholder values in a
  live cluster.
- Restrict access to logs and metrics; redact secrets and personal information
  before logging. Apply retention and access controls to backup objects.
- Test backup integrity and recovery procedures regularly. The contract-state
  export is a reconciliation artifact, not an on-chain state restore mechanism.

## Reporting a vulnerability

Do not report vulnerabilities in a public issue or discussion. Use the private
GitHub Security Advisory reporting link and follow the instructions in
[SECURITY.md](../SECURITY.md). Include affected components and versions, impact,
and a minimal reproduction when available; do not test against funds or systems
you do not own. Do not publish exploit details while a report is being triaged.

For an active incident, follow [INCIDENT_RESPONSE.md](../INCIDENT_RESPONSE.md)
and preserve relevant logs, transaction identifiers, artifact digests, and
timestamps.
