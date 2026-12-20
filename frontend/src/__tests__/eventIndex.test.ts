import { describe, expect, it } from 'vitest'
import { ContractEventIndex, type IndexedEvent } from '../lib/eventIndex'

const event = (id: string, ledger: number, type = 'deposit', accounts: string[] = []): IndexedEvent => ({
  id, ledger, topics: [type], accounts,
})

describe('ContractEventIndex (#1139)', () => {
  it('deduplicates replayed events by id', () => {
    const index = new ContractEventIndex()
    expect(index.add([event('a', 10), event('b', 11)])).toBe(2)
    expect(index.add([event('a', 10), event('c', 12)])).toBe(1)
    expect(index.size).toBe(3)
    expect(index.latestLedger).toBe(12)
  })

  it('queries by type and account through the secondary indexes', () => {
    const index = new ContractEventIndex()
    index.add([
      event('a', 10, 'deposit', ['GAAA']),
      event('b', 11, 'withdraw', ['GAAA']),
      event('c', 12, 'deposit', ['GBBB']),
    ])
    expect(index.query({ type: 'deposit' }).events.map((e) => e.id)).toEqual(['a', 'c'])
    expect(index.query({ account: 'GAAA' }).events.map((e) => e.id)).toEqual(['a', 'b'])
    expect(index.query({ type: 'deposit', account: 'GAAA' }).events.map((e) => e.id)).toEqual(['a'])
    expect(index.query({ type: 'missing' }).events).toEqual([])
  })

  it('keeps ledger order for out-of-order inserts and bounds ranges', () => {
    const index = new ContractEventIndex()
    index.add([event('c', 30), event('a', 10), event('b', 20)])
    expect(index.query().events.map((e) => e.id)).toEqual(['a', 'b', 'c'])
    expect(index.query({ fromLedger: 15, toLedger: 30 }).events.map((e) => e.id)).toEqual(['b', 'c'])
    expect(index.query({ toLedger: 10 }).events.map((e) => e.id)).toEqual(['a'])
  })

  it('paginates with a cursor', () => {
    const index = new ContractEventIndex()
    index.add([event('a', 10), event('b', 11), event('c', 12), event('d', 13)])
    const first = index.query({ limit: 2 })
    expect(first.events.map((e) => e.id)).toEqual(['a', 'b'])
    expect(first.nextCursor).toBe('b')
    const second = index.query({ limit: 2, afterId: first.nextCursor! })
    expect(second.events.map((e) => e.id)).toEqual(['c', 'd'])
    expect(second.nextCursor).toBeNull()
  })

  it('evicts oldest events beyond retention, including index entries', () => {
    const index = new ContractEventIndex(3)
    index.add([
      event('a', 10, 'deposit', ['GAAA']),
      event('b', 11, 'deposit', ['GAAA']),
      event('c', 12, 'withdraw', ['GBBB']),
      event('d', 13, 'withdraw', ['GBBB']),
    ])
    expect(index.size).toBe(3)
    expect(index.has('a')).toBe(false)
    expect(index.query({ account: 'GAAA' }).events.map((e) => e.id)).toEqual(['b'])
    expect(index.query().events.map((e) => e.id)).toEqual(['b', 'c', 'd'])
  })
})
