# ADR-007 — Interactive API documentation from a checked-in OpenAPI spec

| Field | Value |
|---|---|
| **Status** | Accepted |
| **Date** | 2026-12-19 |
| **Deciders** | SAFE-HAVEN contributors |
| **Issue / PR** | #1140 |
| **Supersedes** | — |
| **Superseded by** | — |

---

## Context

API documentation was prose-only (comprehensive reference, examples,
quick reference). Prose examples drift from the served routes silently,
and there was no machine-readable description a reader could render,
try requests from, or generate a client against. The HTTP surface is
small and versioned (`/api/{version}/health`, `/api/{version}/version`),
which makes a spec cheap to keep accurate.

## Decision

- `docs/openapi.yaml` (OpenAPI 3.1) is the machine-readable description
  of the HTTP API, with examples for current, deprecated, and error
  responses.
- `docs/API_INTERACTIVE.md` shows how to render the spec locally
  (Redoc / Swagger UI) and gives copy-paste curl/JavaScript examples
  with the exact expected responses.
- Route changes in `src/api/routes.rs` must update `openapi.yaml` in the
  same PR. If an example and the live response disagree, the live
  response wins and the docs are the bug.

Explicitly not changing: the Soroban contract documentation set
(`API_COMPREHENSIVE.md` etc.), which remains the contract reference.

## Consequences

### Positive

- Readers can try requests interactively and generate clients; examples
  are structured data that tooling can validate.
- Deprecation behaviour (headers, sunset) is documented where clients
  will actually see it.

### Negative / Risks

- The spec is hand-maintained alongside the routes; without a CI check
  it can still drift, mitigated by the same-PR rule above.

## Alternatives Considered

### Alternative A — Generate the spec from code annotations

Accurate by construction, but adds a dependency and annotation burden
across the Rust API for two routes. Revisit if the HTTP surface grows.

### Alternative B — Hosted docs portal

Better discovery, but a hosting/ownership commitment and another place
for content to go stale. Deferred; the checked-in spec can be published
to a portal later without rework.

## References

- `docs/openapi.yaml`, `docs/API_INTERACTIVE.md`
- `src/api/routes.rs`
- Issue #1140
