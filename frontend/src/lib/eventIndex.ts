// ============================================================
//  Contract Event Index
//  In-memory index over Soroban contract events so retrieval is
//  a lookup instead of a full scan / refetch:
//
//    • Deduplication by event id (replayed pages are free)
//    • Secondary indexes by topic (event type) and by account
//    • Ledger-ordered storage with binary-search range queries
//    • Cursor pagination over the ledger-ordered stream
//    • Bounded retention: oldest events evict first, and the
//      secondary indexes evict with them
//
//  The index is transport-agnostic: callers feed it events from
//  Soroban RPC `getEvents` pages (see fetchContractEvents in
//  stellar.ts) and query it locally.
// ============================================================

export interface IndexedEvent {
  /** Stable unique id (RPC event id / paging token). */
  id: string
  /** Ledger sequence the event was emitted in. */
  ledger: number
  /** Contract that emitted the event, when known. */
  contractId?: string
  /** Decoded topics; topic[0] is conventionally the event type. */
  topics: string[]
  /** Accounts referenced by the event (topics/payload), for lookup. */
  accounts?: string[]
  /** Decoded payload, kept opaque to the index. */
  value?: unknown
  txHash?: string
}

export interface EventQuery {
  /** Event type (topic[0]). */
  type?: string
  /** Only events referencing this account. */
  account?: string
  /** Inclusive ledger bounds. */
  fromLedger?: number
  toLedger?: number
  /** Return events after this event id (exclusive), for pagination. */
  afterId?: string
  /** Maximum events to return (default: 100). */
  limit?: number
}

export interface EventPage {
  events: IndexedEvent[]
  /** Pass as `afterId` to fetch the next page; null when exhausted. */
  nextCursor: string | null
}

const DEFAULT_LIMIT = 100
const DEFAULT_MAX_EVENTS = 10_000

function compareEvents(a: IndexedEvent, b: IndexedEvent): number {
  if (a.ledger !== b.ledger) return a.ledger - b.ledger
  return a.id < b.id ? -1 : a.id > b.id ? 1 : 0
}

/** First index in `sorted` whose ledger is >= `ledger`. */
function lowerBoundLedger(sorted: IndexedEvent[], ledger: number): number {
  let lo = 0
  let hi = sorted.length
  while (lo < hi) {
    const mid = (lo + hi) >> 1
    if (sorted[mid].ledger < ledger) lo = mid + 1
    else hi = mid
  }
  return lo
}

export class ContractEventIndex {
  /** Ledger-ordered primary store. */
  private ordered: IndexedEvent[] = []
  private byId = new Map<string, IndexedEvent>()
  private byType = new Map<string, Set<string>>()
  private byAccount = new Map<string, Set<string>>()
  private readonly maxEvents: number

  constructor(maxEvents: number = DEFAULT_MAX_EVENTS) {
    if (!Number.isFinite(maxEvents) || maxEvents < 1) {
      throw new Error('[eventIndex] maxEvents must be a positive number')
    }
    this.maxEvents = Math.floor(maxEvents)
  }

  get size(): number {
    return this.byId.size
  }

  /** Highest ledger indexed, or null when empty. */
  get latestLedger(): number | null {
    return this.ordered.length ? this.ordered[this.ordered.length - 1].ledger : null
  }

  has(id: string): boolean {
    return this.byId.has(id)
  }

  /**
   * Add events to the index. Already-known ids are skipped, so replaying
   * an RPC page (e.g. after a reconnect) does not duplicate entries.
   * Returns how many events were newly indexed.
   */
  add(events: Iterable<IndexedEvent>): number {
    let added = 0
    for (const event of events) {
      if (this.byId.has(event.id)) continue
      this.byId.set(event.id, event)
      // Insert keeping ledger order; RPC pages normally arrive in order,
      // so this is an append in the common case.
      const at = lowerBoundLedger(this.ordered, event.ledger)
      let insertAt = at
      while (insertAt < this.ordered.length && compareEvents(this.ordered[insertAt], event) < 0) {
        insertAt++
      }
      this.ordered.splice(insertAt, 0, event)
      const type = event.topics[0]
      if (type !== undefined) {
        let set = this.byType.get(type)
        if (!set) this.byType.set(type, (set = new Set()))
        set.add(event.id)
      }
      for (const account of event.accounts ?? []) {
        let set = this.byAccount.get(account)
        if (!set) this.byAccount.set(account, (set = new Set()))
        set.add(event.id)
      }
      added++
    }
    this.evictOverflow()
    return added
  }

  private evictOverflow(): void {
    const overflow = this.ordered.length - this.maxEvents
    if (overflow <= 0) return
    const evicted = this.ordered.splice(0, overflow)
    for (const event of evicted) {
      this.byId.delete(event.id)
      const type = event.topics[0]
      if (type !== undefined) this.byType.get(type)?.delete(event.id)
      for (const account of event.accounts ?? []) {
        this.byAccount.get(account)?.delete(event.id)
      }
    }
  }

  /**
   * Query the index. Type/account filters resolve through the secondary
   * indexes; ledger bounds binary-search the ordered store. Results are
   * in ledger order and paginate with `afterId`/`nextCursor`.
   */
  query(query: EventQuery = {}): EventPage {
    const limit = Math.max(1, Math.floor(query.limit ?? DEFAULT_LIMIT))

    // Candidate id set from the most selective secondary index available.
    let candidates: Set<string> | null = null
    if (query.type !== undefined) candidates = this.byType.get(query.type) ?? new Set()
    if (query.account !== undefined) {
      const accountIds = this.byAccount.get(query.account) ?? new Set<string>()
      candidates = candidates === null
        ? accountIds
        : new Set([...candidates].filter((id) => accountIds.has(id)))
    }

    const start = query.fromLedger !== undefined
      ? lowerBoundLedger(this.ordered, query.fromLedger)
      : 0
    const events: IndexedEvent[] = []
    // An evicted/unknown cursor restarts from the range start rather
    // than returning nothing.
    let pastCursor = query.afterId === undefined || !this.byId.has(query.afterId)
    let nextCursor: string | null = null

    for (let i = start; i < this.ordered.length; i++) {
      const event = this.ordered[i]
      if (query.toLedger !== undefined && event.ledger > query.toLedger) break
      if (!pastCursor) {
        if (event.id === query.afterId) pastCursor = true
        continue
      }
      if (candidates !== null && !candidates.has(event.id)) continue
      if (events.length === limit) {
        nextCursor = events[events.length - 1].id
        break
      }
      events.push(event)
    }
    return { events, nextCursor }
  }

  clear(): void {
    this.ordered = []
    this.byId.clear()
    this.byType.clear()
    this.byAccount.clear()
  }
}
