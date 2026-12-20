// ============================================================
//  IndexedDB deposit cache (issues #1136, #1137)
//
//  Query/indexing optimization for the deposit list: deposits
//  are stored once per (depositor, depositId) with secondary
//  indexes on depositor and unlockTime, so reads for the
//  connected wallet and "unlocking soon" lookups are index
//  range scans instead of full-table scans. Writes happen in
//  a single transaction per refresh (batch write, #1134).
//  The cache also lets the dashboard render offline (#1137)
//  while a chain refresh is in flight or unavailable.
//
//  Every entry point degrades to a no-op when IndexedDB is
//  unavailable (SSR, tests, private-mode restrictions).
// ============================================================

import type { Deposit } from '../types'

const DB_NAME = 'safe-haven'
const DB_VERSION = 1
const STORE = 'deposits'

interface CachedDeposit extends Omit<Deposit, 'amount'> {
  depositor: string
  // bigint is not structured-cloneable everywhere; store as string.
  amount: string
  cachedAt: number
}

function openDb(): Promise<IDBDatabase | null> {
  if (typeof indexedDB === 'undefined' || import.meta.env?.MODE === 'test') return Promise.resolve(null)
  return new Promise((resolve) => {
    const request = indexedDB.open(DB_NAME, DB_VERSION)
    request.onupgradeneeded = () => {
      const db = request.result
      if (!db.objectStoreNames.contains(STORE)) {
        const store = db.createObjectStore(STORE, { keyPath: ['depositor', 'depositId'] })
        store.createIndex('by_depositor', 'depositor', { unique: false })
        store.createIndex('by_depositor_unlock', ['depositor', 'unlockTime'], { unique: false })
      }
    }
    request.onsuccess = () => resolve(request.result)
    request.onerror = () => resolve(null)
    request.onblocked = () => resolve(null)
  })
}

function tx<T>(db: IDBDatabase, mode: IDBTransactionMode, run: (store: IDBObjectStore) => IDBRequest<T>): Promise<T | null> {
  return new Promise((resolve) => {
    try {
      const request = run(db.transaction(STORE, mode).objectStore(STORE))
      request.onsuccess = () => resolve(request.result)
      request.onerror = () => resolve(null)
    } catch {
      resolve(null)
    }
  })
}

/** Replace the cached deposit set for a depositor in one transaction. */
export async function cacheDeposits(depositor: string, deposits: Deposit[]): Promise<void> {
  const db = await openDb()
  if (!db) return
  const cachedAt = Date.now()
  await new Promise<void>((resolve) => {
    try {
      const transaction = db.transaction(STORE, 'readwrite')
      const store = transaction.objectStore(STORE)
      // Drop rows the chain no longer reports, then write the fresh set.
      const cursorRequest = store.index('by_depositor').openCursor(IDBKeyRange.only(depositor))
      cursorRequest.onsuccess = () => {
        const cursor = cursorRequest.result
        if (cursor) {
          if (!deposits.some((d) => d.depositId === (cursor.value as CachedDeposit).depositId)) cursor.delete()
          cursor.continue()
        } else {
          for (const deposit of deposits) {
            store.put({ ...deposit, depositor, amount: deposit.amount.toString(), cachedAt } satisfies CachedDeposit)
          }
        }
      }
      transaction.oncomplete = () => resolve()
      transaction.onerror = () => resolve()
      transaction.onabort = () => resolve()
    } catch {
      resolve()
    }
  })
  db.close()
}

/** Index range scan for one depositor's cached deposits, oldest unlock first. */
export async function readCachedDeposits(depositor: string): Promise<Deposit[]> {
  const db = await openDb()
  if (!db) return []
  const rows = await tx<CachedDeposit[]>(db, 'readonly', (store) =>
    store.index('by_depositor_unlock').getAll(
      IDBKeyRange.bound([depositor, 0], [depositor, Number.MAX_SAFE_INTEGER]),
    ) as IDBRequest<CachedDeposit[]>)
  db.close()
  if (!rows) return []
  return rows.map(({ cachedAt: _cachedAt, amount, ...rest }) => ({
    ...rest,
    amount: BigInt(amount),
    // Cached rows are a rendering/offline aid only; unlock state must be
    // re-verified against the chain before withdrawal is offered.
    unlockVerified: false,
  }))
}
