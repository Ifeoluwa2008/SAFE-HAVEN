// ============================================================
//  Balance Sync Service
//  Continuously fetches and delivers the native XLM balance for
//  a connected wallet. Supports:
//    • 5-second polling (default)
//    • Optional WebSocket fast-path with heartbeat watchdog, bounded
//      reconnect with exponential backoff, and polling as safety net
//    • Page Visibility API — suspends when tab is hidden
//    • At-most-one in-flight request guard (AbortController)
//    • Debounced start on rapid address changes
//    • Consecutive failure counter with toast escalation at 3
//
//  This module has NO React dependency — it is a plain TypeScript
//  singleton that WalletContext wires up via callbacks.
// ============================================================

import { CONFIG } from '../config'

// ----------------------------------------------------------------
//  Public types
// ----------------------------------------------------------------

/** Callbacks supplied by WalletContext when starting a sync session */
export interface BalanceSyncCallbacks {
  /** Called after every successful Horizon fetch */
  onSuccess: (balance: string, timestamp: Date) => void
  /**
   * Called after every failed fetch.
   * `consecutiveCount` is the running failure streak (resets to 0 on success).
   */
  onError: (message: string, consecutiveCount: number) => void
}

/** Options for startSync — separated from callbacks for clarity */
export interface BalanceSyncOptions {
  /** Polling interval in milliseconds (default: 5000) */
  pollIntervalMs?: number
  /** Debounce delay in milliseconds for rapid address changes (default: 300) */
  debounceMs?: number
  /** Horizon base URL — defaults to CONFIG.HORIZON_URL */
  horizonUrl?: string
  /** Soroban RPC URL used for WebSocket capability check — defaults to CONFIG.RPC_URL */
  rpcUrl?: string
  /**
   * Silence budget for an open WebSocket (default: 30000). If no message
   * arrives within this window the socket is treated as stalled, polling
   * resumes, and a reconnect is attempted.
   */
  wsHeartbeatTimeoutMs?: number
  /** Base delay for WebSocket reconnect backoff (default: 1000) */
  wsReconnectBaseDelayMs?: number
  /** Maximum WebSocket reconnect attempts before polling-only (default: 5) */
  wsReconnectMaxAttempts?: number
}

// ----------------------------------------------------------------
//  Internal types
// ----------------------------------------------------------------

interface HorizonBalance {
  asset_type: string
  balance: string // decimal string e.g. "1234.5000000"
}

interface HorizonAccount {
  balances: HorizonBalance[]
}

const DEFAULT_OPTIONS: Required<BalanceSyncOptions> = {
  pollIntervalMs: 5_000,
  debounceMs: 300,
  horizonUrl: CONFIG.HORIZON_URL,
  rpcUrl: CONFIG.RPC_URL,
  wsHeartbeatTimeoutMs: 30_000,
  wsReconnectBaseDelayMs: 1_000,
  wsReconnectMaxAttempts: 5,
}

// ----------------------------------------------------------------
//  Module-level singleton state
//  (only one wallet can be active at a time)
// ----------------------------------------------------------------

let _pollTimer:            ReturnType<typeof setInterval> | null = null
let _abortController:      AbortController | null               = null
let _ws:                   WebSocket | null                     = null
let _consecutiveFailures:  number                               = 0
let _debounceTimer:        ReturnType<typeof setTimeout> | null = null
let _paused:               boolean                              = false
let _currentAddress:       string | null                        = null
let _callbacks:            BalanceSyncCallbacks | null          = null
let _options:              Required<BalanceSyncOptions>         = { ...DEFAULT_OPTIONS }
let _visibilityRegistered: boolean                              = false
let _wsWatchdogTimer:      ReturnType<typeof setTimeout> | null  = null
let _wsReconnectTimer:     ReturnType<typeof setTimeout> | null  = null
let _wsReconnectAttempts:  number                                = 0
let _pendingRefresh:       boolean                               = false

// ----------------------------------------------------------------
//  Horizon response parsing
// ----------------------------------------------------------------

function parseNativeBalance(data: HorizonAccount): string {
  const native = data.balances.find((b) => b.asset_type === 'native')
  return native?.balance ?? '0.0000000'
}

// ----------------------------------------------------------------
//  Core fetch
// ----------------------------------------------------------------

/**
 * Fetch the balance for `address` from Horizon, notify callbacks,
 * and update module state accordingly.
 *
 * - HTTP 404  → treated as unfunded account; calls onSuccess('0.0000000')
 * - AbortError → silently swallowed (stopSync was called; not a real failure)
 * - Other errors → increments failure counter, calls onError
 */
async function _fetchOnce(address: string): Promise<void> {
  // Create a fresh abort controller for this request
  const controller = new AbortController()
  _abortController = controller

  try {
    const url = `${_options.horizonUrl}/accounts/${address}`
    const response = await fetch(url, { signal: controller.signal })

    // Clear the controller reference now that the fetch has settled
    if (_abortController === controller) {
      _abortController = null
    }

    // 404 = account not yet funded on-chain — treat as zero balance, not an error
    if (response.status === 404) {
      _consecutiveFailures = 0
      _callbacks?.onSuccess('0.0000000', new Date())
      return
    }

    if (!response.ok) {
      throw new Error(`Horizon HTTP ${response.status}`)
    }

    const data = (await response.json()) as HorizonAccount
    const balance = parseNativeBalance(data)

    _consecutiveFailures = 0
    _callbacks?.onSuccess(balance, new Date())
  } catch (err: unknown) {
    // Clear the controller reference if it's still the one we created
    if (_abortController === controller) {
      _abortController = null
    }

    // AbortError means stopSync() was called — not a real failure
    if (err instanceof Error && err.name === 'AbortError') {
      return
    }

    _consecutiveFailures += 1
    const message = err instanceof Error ? err.message : String(err)
    _callbacks?.onError(message, _consecutiveFailures)
  }
}

/**
 * Fetch with refresh coalescing: a refresh requested while a fetch is in
 * flight (e.g. a burst of WebSocket account-change events) queues exactly
 * one follow-up fetch instead of being dropped, so the balance cannot be
 * left stale until the next poll/event.
 */
async function _fetchAndNotify(address: string): Promise<void> {
  if (_abortController) {
    _pendingRefresh = true
    return
  }
  await _fetchOnce(address)
  while (_pendingRefresh && _currentAddress === address && !_paused) {
    _pendingRefresh = false
    await _fetchOnce(address)
  }
  _pendingRefresh = false
}

// ----------------------------------------------------------------
//  Page Visibility API handler
// ----------------------------------------------------------------

function _onVisibilityChange(): void {
  if (document.hidden) {
    _paused = true
  } else {
    _paused = false
    // Resume immediately: trigger a fetch now without waiting for the next tick
    if (_currentAddress) {
      void _fetchAndNotify(_currentAddress)
    }
  }
}

// ----------------------------------------------------------------
//  Poller
// ----------------------------------------------------------------

function _stopPoller(): void {
  _stopPoller()
  _clearWsWatchdog()
  if (_wsReconnectTimer !== null) {
    clearTimeout(_wsReconnectTimer)
    _wsReconnectTimer = null
  }
  _wsReconnectAttempts = 0
  _pendingRefresh = false
}

function _startPoller(
  address: string,
  intervalMs: number,
): void {
  // Idempotent: error+close (or watchdog+close) must not stack pollers.
  _stopPoller()
  _pollTimer = setInterval(() => {
    if (_paused) return // tab hidden — skip
    // A tick during an in-flight fetch queues one follow-up (coalesced).
    void _fetchAndNotify(address)
  }, intervalMs)
}

// ----------------------------------------------------------------
//  WebSocket capability check
// ----------------------------------------------------------------

/**
 * Check at runtime whether the configured Soroban RPC endpoint supports
 * WebSocket event streaming. Returns true only if a WebSocket can be opened
 * and a valid subscription acknowledgement is received within 3 seconds.
 * All errors are caught — the function never throws.
 */
export async function checkWebSocketCapability(rpcUrl: string): Promise<boolean> {
  return new Promise<boolean>((resolve) => {
    const wsUrl = rpcUrl
      .replace(/^https:\/\//, 'wss://')
      .replace(/^http:\/\//, 'ws://')

    let settled = false
    const settle = (result: boolean): void => {
      if (settled) return
      settled = true
      try { ws.close() } catch { /* ignore */ }
      clearTimeout(timer)
      resolve(result)
    }

    let ws: WebSocket
    try {
      ws = new WebSocket(wsUrl)
    } catch {
      resolve(false)
      return
    }

    // 3-second timeout
    const timer = setTimeout(() => settle(false), 3_000)

    ws.addEventListener('open', () => {
      // Send a minimal JSON-RPC subscription probe
      try {
        ws.send(JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'getEvents', params: {} }))
      } catch {
        settle(false)
      }
    })

    ws.addEventListener('message', () => {
      // Any message back counts as "capable"
      settle(true)
    })

    ws.addEventListener('error', () => settle(false))
    ws.addEventListener('close', () => settle(false))
  })
}

// ----------------------------------------------------------------
//  WebSocket subscription (optional fast-path)
// ----------------------------------------------------------------

function _clearWsWatchdog(): void {
  if (_wsWatchdogTimer !== null) {
    clearTimeout(_wsWatchdogTimer)
    _wsWatchdogTimer = null
  }
}

function _armWsWatchdog(address: string, ws: WebSocket): void {
  _clearWsWatchdog()
  _wsWatchdogTimer = setTimeout(() => {
    _wsWatchdogTimer = null
    if (_ws !== ws || _currentAddress !== address) return
    // Open but silent: the socket is stalled, not healthy. Close it and
    // let the close handler resume polling + schedule a reconnect.
    console.warn('[balanceSyncService] WebSocket heartbeat timeout, reconnecting')
    try { ws.close(4000) } catch { /* ignore */ }
    _handleWsDrop(address, ws, 'heartbeat timeout')
  }, _options.wsHeartbeatTimeoutMs)
}

function _scheduleWsReconnect(address: string): void {
  if (_wsReconnectTimer !== null) return
  if (_wsReconnectAttempts >= _options.wsReconnectMaxAttempts) return
  const delay = Math.min(
    _options.wsReconnectBaseDelayMs * 2 ** _wsReconnectAttempts,
    30_000,
  )
  _wsReconnectAttempts += 1
  _wsReconnectTimer = setTimeout(() => {
    _wsReconnectTimer = null
    if (_currentAddress !== address || _ws !== null) return
    _startWebSocket(address)
  }, delay)
}

function _handleWsDrop(address: string, ws: WebSocket, reason: string): void {
  // Only the current socket may trigger fallback; a stale socket's
  // error+close pair must not stack pollers or reconnect timers.
  if (_ws !== ws) return
  console.warn(`[balanceSyncService] WebSocket ${reason}, falling back to polling`)
  _ws = null
  _clearWsWatchdog()
  if (_currentAddress !== address) return
  _startPoller(address, _options.pollIntervalMs)
  _scheduleWsReconnect(address)
}

function _startWebSocket(address: string): void {
  const wsUrl = _options.rpcUrl
    .replace(/^https:\/\//, 'wss://')
    .replace(/^http:\/\//, 'ws://')

  let ws: WebSocket
  try {
    ws = new WebSocket(wsUrl)
  } catch (e) {
    console.warn('[balanceSyncService] WebSocket construction failed, falling back to polling:', e)
    _startPoller(address, _options.pollIntervalMs)
    _scheduleWsReconnect(address)
    return
  }

  _ws = ws

  ws.addEventListener('open', () => {
    if (_ws !== ws) return
    _wsReconnectAttempts = 0
    // The fast-path is live again; polling was only a safety net.
    _stopPoller()
    _armWsWatchdog(address, ws)
    try {
      ws.send(JSON.stringify({
        jsonrpc: '2.0',
        id: 1,
        method: 'subscribeAccount',
        params: { account: address },
      }))
    } catch (e) {
      console.warn('[balanceSyncService] WebSocket send failed:', e)
    }
  })

  ws.addEventListener('message', (event: MessageEvent) => {
    if (_ws !== ws) return
    _armWsWatchdog(address, ws)
    try {
      const data = JSON.parse(event.data as string) as Record<string, unknown>
      // Trigger a balance fetch on account-change events for the current
      // address; bursts coalesce into one follow-up fetch.
      if (
        data['type'] === 'account' &&
        (data['account'] === address || data['id'] === address) &&
        _currentAddress === address
      ) {
        void _fetchAndNotify(address)
      }
    } catch {
      // Unparseable message — ignore
    }
  })

  ws.addEventListener('error', () => _handleWsDrop(address, ws, 'error'))

  ws.addEventListener('close', (event: CloseEvent) => {
    if (event.code !== 1000) {
      // Unexpected close — fall back to polling and reconnect with backoff.
      _handleWsDrop(address, ws, `closed unexpectedly (code ${event.code})`)
    } else if (_ws === ws) {
      _ws = null
      _clearWsWatchdog()
    }
  })
}

// ----------------------------------------------------------------
//  Internal session starter (called after debounce)
// ----------------------------------------------------------------

async function _doStartSync(
  address: string,
  callbacks: BalanceSyncCallbacks,
  options: Required<BalanceSyncOptions>,
): Promise<void> {
  // Clean up any existing session first
  stopSync()

  // Store session state
  _currentAddress = address
  _callbacks      = callbacks
  _options        = options

  // Register page visibility listener (idempotent)
  if (!_visibilityRegistered) {
    document.addEventListener('visibilitychange', _onVisibilityChange)
    _visibilityRegistered = true
  }

  // Fetch immediately without waiting for the first interval
  await _fetchAndNotify(address)

  // Only continue if this session is still active (stopSync may have been called)
  if (_currentAddress !== address) return

  // Attempt WebSocket fast-path; fall back to polling if not supported
  const wsSupported = await checkWebSocketCapability(options.rpcUrl)
  if (_currentAddress !== address) return // guard again after async gap

  if (wsSupported) {
    _startWebSocket(address)
  } else {
    _startPoller(address, options.pollIntervalMs)
  }
}

// ----------------------------------------------------------------
//  Public API
// ----------------------------------------------------------------

/**
 * Stop all polling, close any open WebSocket, and reset all module state.
 * Safe to call even if no sync is active.
 */
export function stopSync(): void {
  if (_debounceTimer !== null) {
    clearTimeout(_debounceTimer)
    _debounceTimer = null
  }

  if (_pollTimer !== null) {
    clearInterval(_pollTimer)
    _pollTimer = null
  }

  if (_abortController !== null) {
    _abortController.abort()
    _abortController = null
  }

  if (_ws !== null) {
    try { _ws.close(1000) } catch { /* ignore */ }
    _ws = null
  }

  if (_visibilityRegistered) {
    document.removeEventListener('visibilitychange', _onVisibilityChange)
    _visibilityRegistered = false
  }

  _consecutiveFailures = 0
  _paused              = false
  _currentAddress      = null
  _callbacks           = null
  _options             = { ...DEFAULT_OPTIONS }
}

/**
 * Start (or restart) the balance sync for a given wallet address.
 * Safe to call repeatedly: any existing session is cleanly stopped first.
 *
 * Calls are debounced by `options.debounceMs` (default 300 ms) to absorb
 * rapid consecutive calls during React re-renders.
 *
 * @returns A cleanup function; call it to stop the sync (e.g. from useEffect cleanup).
 */
export function startSync(
  address: string,
  callbacks: BalanceSyncCallbacks,
  options?: BalanceSyncOptions,
): () => void {
  const resolved: Required<BalanceSyncOptions> = {
    ...DEFAULT_OPTIONS,
    ...options,
  }

  // Clear any pending debounce
  if (_debounceTimer !== null) {
    clearTimeout(_debounceTimer)
    _debounceTimer = null
  }

  _debounceTimer = setTimeout(() => {
    _debounceTimer = null
    void _doStartSync(address, callbacks, resolved)
  }, resolved.debounceMs)

  return stopSync
}

/**
 * Trigger an immediate, on-demand balance fetch outside the normal poll cycle.
 * Uses the same callbacks registered in the current startSync call.
 *
 * - Returns early (no-op) if a fetch is already in flight.
 * - Throws if called when no sync session is active.
 */
export async function refreshBalance(): Promise<void> {
  if (_currentAddress === null) {
    throw new Error('[balanceSyncService] refreshBalance() called with no active sync session')
  }

  // If a fetch is already in flight, queue one coalesced follow-up.
  await _fetchAndNotify(_currentAddress)
}
