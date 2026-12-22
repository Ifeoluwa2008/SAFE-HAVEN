/**
 * NetworkFeeSelector — lets users pick a transaction fee tier (slow / normal / fast).
 *
 * Displays live stroops values derived from recent network activity via
 * useNetworkFees().  Falls back gracefully to static multiples of BASE_FEE
 * when the RPC fee-stats endpoint is unavailable.
 */

import type { FeeTier } from '../hooks/useNetworkFees'
import type { NetworkFeeStats } from '../hooks/useNetworkFees'

interface NetworkFeeSelectorProps {
  feeStats: NetworkFeeStats
  selectedTier: FeeTier
  onSelect: (tier: FeeTier, stroops: number) => void
  /** Whether the selector should be non-interactive (e.g. during tx submission) */
  disabled?: boolean
}

const TIER_ORDER: FeeTier[] = ['slow', 'normal', 'fast']

const TIER_COLORS: Record<FeeTier, { ring: string; badge: string; label: string }> = {
  slow:   { ring: 'ring-slate-600',  badge: 'bg-slate-700 text-slate-300',  label: 'text-slate-300' },
  normal: { ring: 'ring-stellar-500', badge: 'bg-stellar-900/60 text-stellar-300', label: 'text-stellar-300' },
  fast:   { ring: 'ring-green-600',  badge: 'bg-green-900/50 text-green-300', label: 'text-green-300' },
}

/** Format a stroops amount as a readable fee string */
function formatStroops(stroops: number): string {
  if (stroops < 1_000) return `${stroops} stroops`
  if (stroops < 1_000_000) return `${(stroops / 1_000).toFixed(2)}k stroops`
  return `${(stroops / 1_000_000).toFixed(2)}M stroops`
}

export function NetworkFeeSelector({
  feeStats,
  selectedTier,
  onSelect,
  disabled = false,
}: NetworkFeeSelectorProps) {
  const { tiers, isLive, isLoading, lastFetched } = feeStats

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between">
        <span className="text-xs font-medium text-slate-400 uppercase tracking-wide">
          Transaction fee
        </span>
        <div className="flex items-center gap-1.5 text-xs">
          {isLoading ? (
            <span className="text-slate-500 flex items-center gap-1">
              <span className="w-2.5 h-2.5 border border-slate-500 border-t-slate-300 rounded-full animate-spin inline-block" />
              Fetching…
            </span>
          ) : isLive ? (
            <span className="text-green-500 flex items-center gap-1" title={`Updated ${lastFetched ?? ''}`}>
              <span className="w-1.5 h-1.5 rounded-full bg-green-500 inline-block" />
              Live
            </span>
          ) : (
            <span className="text-slate-500" title="Using fallback estimates">
              Estimated
            </span>
          )}
        </div>
      </div>

      {/* Tier buttons */}
      <div className="grid grid-cols-3 gap-2">
        {TIER_ORDER.map((tier) => {
          const info     = tiers[tier]
          const colors   = TIER_COLORS[tier]
          const selected = selectedTier === tier

          return (
            <button
              key={tier}
              type="button"
              disabled={disabled}
              onClick={() => onSelect(tier, info.stroops)}
              className={[
                'flex flex-col items-center gap-1 rounded-xl p-2.5 text-center transition-all',
                'border border-transparent focus:outline-none focus:ring-2 focus:ring-offset-1 focus:ring-offset-slate-900',
                selected
                  ? `bg-slate-800 ring-1 ${colors.ring}`
                  : 'bg-slate-900/60 hover:bg-slate-800/80',
                disabled ? 'opacity-50 cursor-not-allowed' : 'cursor-pointer',
              ].join(' ')}
            >
              <span className={`text-xs font-semibold ${selected ? colors.label : 'text-slate-400'}`}>
                {info.label}
              </span>
              <span className="text-[11px] text-slate-300 font-mono leading-tight">
                {formatStroops(info.stroops)}
              </span>
              <span className="text-[10px] text-slate-500 leading-tight">
                {info.hint}
              </span>
            </button>
          )
        })}
      </div>

      {/* Selected fee summary */}
      <p className="text-xs text-slate-500">
        Fee:{' '}
        <span className="font-medium text-slate-300">
          {formatStroops(tiers[selectedTier].stroops)}
        </span>
        {' '}per operation
        {!isLive && (
          <span className="ml-1 text-slate-600">
            (fallback — live data unavailable)
          </span>
        )}
      </p>
    </div>
  )
}
