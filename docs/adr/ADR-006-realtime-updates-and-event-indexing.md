# ADR-006 — Real-time updates: WebSocket fast-path with polling safety net, indexed event retrieval

| Field | Value |
|---|---|
| **Status** | Accepted |
| **Date** | 2026-12-19 |
| **Deciders** | SAFE-HAVEN contributors |
| **Issue / PR** | #1138, #1139 |
| **Supersedes** | — |
| **Superseded by** | — |

---

## Context

Balance updates used a WebSocket fast-path that, once open, replaced
polling entirely. A socket that stayed open but stopped delivering
messages (half-open connection, stalled proxy, silent server) therefore
froze the displayed balance indefinitely: no error, no close, no poll.
Error and close handlers could also both fire and stack multiple pollers,
and an account-change event arriving during an in-flight fetch was
dropped, leaving the balance stale until the next event.

Contract events had no retrieval layer at all: any consumer would have to
refetch `getEvents` pages from the RPC and scan them linearly, repeating
that work on every read.

## Decision

- The WebSocket is a fast-path, never the only path. An open socket is
  supervised by a heartbeat watchdog (default 30s of silence): on expiry
  the socket is closed, polling resumes immediately, and reconnect is
  attempted with exponential backoff (1s base, 30s cap, 5 attempts)
  before settling into polling-only.
- Poller start is idempotent and only the current socket may trigger
  fallback, so error+close pairs cannot stack timers.
- Refresh requests coalesce: a request during an in-flight fetch queues
  exactly one follow-up fetch instead of being dropped or stacking.
- Contract events are retrieved through an in-memory index
  (`frontend/src/lib/eventIndex.ts`): deduplicated by event id, indexed
  by type (topic[0]) and account, ledger-ordered with binary-search range
  queries and cursor pagination, with bounded retention. RPC fetching
  (`fetchContractEvents`) is incremental from the latest indexed ledger.

Explicitly not changing: the polling interval, Horizon as the balance
source of truth, and the contract's event schema.

## Consequences

### Positive

- A stalled socket degrades to polling within one heartbeat window
  instead of freezing the UI; recovery is automatic when the socket
  works again.
- Event reads after the first fetch are local lookups; reconnect replays
  are deduplicated instead of duplicating entries.

### Negative / Risks

- During reconnect backoff the client polls, so a flapping socket costs
  polling traffic (bounded by the attempt cap).
- The event index is in-memory and per-session; it is a retrieval cache,
  not a durable indexer, and retention eviction can drop old events.

## Alternatives Considered

### Alternative A — Polling only

Simple and robust, but adds up to one poll interval of latency to every
balance change and constant request load. Rejected: the fast-path already
existed; it needed supervision, not removal.

### Alternative B — WebSocket only with reconnect

Reconnect handles closes but not silent stalls, which are exactly the
failure mode that freezes the UI. Rejected without a watchdog + polling
safety net.

### Alternative C — Server-side event indexer service

Durable and shared, but a new service to operate for a frontend read
path. Deferred until event volume or cross-client queries require it;
the index interface (type/account/ledger/cursor) mirrors what such a
service would expose.

## References

- `frontend/src/lib/balanceSyncService.ts`
- `frontend/src/lib/eventIndex.ts`, `frontend/src/lib/stellar.ts`
- Issues #1138, #1139
