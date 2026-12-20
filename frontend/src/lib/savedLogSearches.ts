import type { ContractOperation, LogEntryStatus, LogFilters } from '../types/logs'

const STORAGE_KEY = 'safe-haven-saved-contract-log-searches'

/** A named contract-log query persisted in browser storage. */
export interface SavedLogSearch {
  id: string
  name: string
  query: string
  filters: LogFilters
}

interface StoredLogFilters {
  operation?: ContractOperation
  status?: LogEntryStatus
  dateFrom?: string
  dateTo?: string
}

interface StoredLogSearch {
  id: string
  name: string
  query: string
  filters: StoredLogFilters
}

const OPERATIONS = new Set<string>([
  'deposit',
  'deposit_for',
  'deposit_by_ledger',
  'withdraw',
  'withdraw_to',
  'cancel_deposit',
  'register_staker',
  'claim_staker_rewards',
  'emergency_withdraw',
  'pause',
  'unpause',
  'transfer_admin',
  'accept_admin',
  'renounce_admin',
  'initialize',
])

const STATUSES = new Set<string>(['pending', 'success', 'error'])

/** Loads and validates saved contract-log searches from browser storage. */
export function loadSavedLogSearches(): SavedLogSearch[] {
  const stored = globalThis.localStorage.getItem(STORAGE_KEY)
  if (!stored) {
    return []
  }

  const parsed: unknown = JSON.parse(stored)
  if (!Array.isArray(parsed)) {
    throw new Error('Saved searches have an invalid format.')
  }

  return parsed.map(parseSavedSearch)
}

/** Persists saved contract-log searches in browser storage. */
export function saveSavedLogSearches(searches: SavedLogSearch[]): void {
  const stored: StoredLogSearch[] = searches.map(search => ({
    id: search.id,
    name: search.name,
    query: search.query,
    filters: {
      ...(search.filters.operation ? { operation: search.filters.operation } : {}),
      ...(search.filters.status ? { status: search.filters.status } : {}),
      ...(search.filters.dateFrom ? { dateFrom: search.filters.dateFrom.toISOString() } : {}),
      ...(search.filters.dateTo ? { dateTo: search.filters.dateTo.toISOString() } : {}),
    },
  }))

  globalThis.localStorage.setItem(STORAGE_KEY, JSON.stringify(stored))
}

function parseSavedSearch(value: unknown): SavedLogSearch {
  if (!isRecord(value) || typeof value.id !== 'string' || typeof value.name !== 'string' ||
      typeof value.query !== 'string' || !isRecord(value.filters)) {
    throw new Error('A saved search has an invalid format.')
  }

  const { operation, status, dateFrom, dateTo } = value.filters
  if ((operation !== undefined && !isContractOperation(operation)) ||
      (status !== undefined && !isLogEntryStatus(status)) ||
      (dateFrom !== undefined && !isValidDate(dateFrom)) ||
      (dateTo !== undefined && !isValidDate(dateTo))) {
    throw new Error('A saved search contains invalid filters.')
  }

  return {
    id: value.id,
    name: value.name,
    query: value.query,
    filters: {
      ...(isContractOperation(operation) ? { operation } : {}),
      ...(isLogEntryStatus(status) ? { status } : {}),
      ...(isValidDate(dateFrom) ? { dateFrom: new Date(dateFrom) } : {}),
      ...(isValidDate(dateTo) ? { dateTo: new Date(dateTo) } : {}),
    },
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function isValidDate(value: unknown): value is string {
  return typeof value === 'string' && !Number.isNaN(Date.parse(value))
}

function isContractOperation(value: unknown): value is ContractOperation {
  return typeof value === 'string' && OPERATIONS.has(value)
}

function isLogEntryStatus(value: unknown): value is LogEntryStatus {
  return typeof value === 'string' && STATUSES.has(value)
}
