/**
 * useNetworkFees — polls Soroban RPC for live fee statistics and derives
 * slow / normal / fast fee tiers from the most-recent ledger's fee data.
 *
 * The Soroban RPC `getFeeStats` endpoint returns per-operation fee percentiles
 * (p10, p50, p99, max) across the transactions included in the most-recent
 * closed ledger.  We map those into three human tiers:
 *
 *   slow   — p10  (cheapest, may queue behind higher bids in busy periods)
 *   normal — p50  (median; almost always included in the next ledger)
 *   fast   — p99  (near-max; virtually guaranteed next-ledger inclusion)
 *
 * When the endpoint is unavailable we fall back to multiples of Stellar's
 * hard-coded BASE_FEE (100 stroops).
 */

import { useCallback, useEffect, useRef, useState } from 'react'
import { BASE_FEE } from '@stellar/stellar-sdk'
import { getRpc } from '../lib/stellar'

// ----------------------------------------------------------------
// Types
// ----------------------------------------------------------------

export type FeeTier = 'slow' | 'normal' | 'fast'

export interface FeeTierInfo {
  /** Suggested inclusive fee in stroops per operation */
  stroops: number
  /** Human-readable label */
  label: string
  /** Rough inclusion-time hint */
  hint: string
}

export interface NetworkFeeStats {
  /** Fee tiers derived from live RPC data */
  tiers: Record<FeeTier, FeeTierInfo>
  /** Whether the last fetch succeeded */
  isLive: boolean
  /** Whether a fetch is currently in progress */
  isLoading: boolean
  /** ISO string of the last successful fetch, or null */
  lastFetched: string | null
  /** Force an immediate refresh */
  refresh: () => Promise<void>
}

// ----------------------------------------------------------------
// Constants
// ----------------------------------------------------------------

const BASE = Number(BASE_FEE) // 100 stroops

/** Fallback tiers when the RPC is unreachable */
const FALLBACK_TIERS: Record<FeeTier, FeeTierInfo> = {
  slow:   { stroops: BASE,       label: 'Slow',   hint: 'May be delayed in congestion' },
  normal: { stroops: BASE * 10,  label: 'Normal', hint: 'Typically included in 1–2 ledgers' },
  fast:   { stroops: BASE * 100, label: 'Fast',   hint: 'Near-guaranteed next ledger' },
}

const POLL_INTERVAL_MS = 30_000 // refresh every 30 s

// ----------------------------------------------------------------
// Hook
// ----------------------------------------------------------------

/**
 * Returns live fee-tier data fetched from the connected Soroban RPC node.
 * Automatically re-polls every 30 seconds.
 */
export function useNetworkFees(): NetworkFeeStats {
  const [tiers, setTiers] = useState<Record<FeeTier, FeeTierInfo>>(FALLBACK_TIERS)
  const [isLive, setIsLive] = useState(false)
  const [isLoading, setIsLoading] = useState(false)
  const [lastFetched, setLastFetched] = useState<string | null>(null)
  const intervalRef = useRef<ReturnType<typeof setInterval> | null>(null)
  // Prevent state updates after unmount
  const mountedRef = useRef(true)

  const fetchFees = useCallback(async () => {
    setIsLoading(true)
    try {
      const rpc = getRpc()
      // getFeeStats is available in stellar-sdk ≥ 11.3 (soroban-rpc)
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      const stats = await (rpc as any).getFeeStats()

      // The response shape (Soroban RPC spec):
      // stats.sorobanInclusionFee: { p10, p50, p99, max, min }
      // stats.inclusionFee:        { p10, p50, p99, max, min }  (classic)
      // All values are strings representing stroops.
      const soroban = stats?.sorobanInclusionFee ?? stats?.inclusionFee
      if (!soroban) throw new Error('No fee data in response')

      const p10  = Math.max(BASE,       Math.ceil(Number(soroban.p10  ?? BASE)))
      const p50  = Math.max(BASE * 10,  Math.ceil(Number(soroban.p50  ?? BASE * 10)))
      const p99  = Math.max(BASE * 100, Math.ceil(Number(soroban.p99  ?? BASE * 100)))

      if (!mountedRef.current) return

      setTiers({
        slow:   { stroops: p10,  label: 'Slow',   hint: 'May be delayed in congestion' },
        normal: { stroops: p50,  label: 'Normal', hint: 'Typically included in 1–2 ledgers' },
        fast:   { stroops: p99,  label: 'Fast',   hint: 'Near-guaranteed next ledger' },
      })
      setIsLive(true)
      setLastFetched(new Date().toISOString())
    } catch {
      // Keep previous tiers (or fallback); mark as not live
      if (mountedRef.current) {
        setIsLive(false)
      }
    } finally {
      if (mountedRef.current) setIsLoading(false)
    }
  }, [])

  useEffect(() => {
    mountedRef.current = true
    void fetchFees()
    intervalRef.current = setInterval(() => void fetchFees(), POLL_INTERVAL_MS)
    return () => {
      mountedRef.current = false
      if (intervalRef.current) clearInterval(intervalRef.current)
    }
  }, [fetchFees])

  return { tiers, isLive, isLoading, lastFetched, refresh: fetchFees }
}
