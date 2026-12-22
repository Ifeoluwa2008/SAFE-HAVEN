import { useCallback, useContext } from 'react'
import { Contract, TransactionBuilder, BASE_FEE, nativeToScVal } from '@stellar/stellar-sdk'
import { getRpc } from '../lib/stellar'
import { CONFIG } from '../config'
import { PriceContext } from '../context/PriceContext'

export interface GasCostBreakdown {
  baseFee: number
  executionCost: number
  storageCost: number
  totalCost: number
  totalCostInUsd: number
}

export interface GasEstimate {
  success: boolean
  breakdown?: GasCostBreakdown
  error?: string
  /** Stroops per XLM (always 10_000_000) */
  stroopsPerUnit?: number
}

/** Stroops in one XLM */
const STROOPS_PER_XLM = 10_000_000

/**
 * Simulate a transaction and extract gas cost information.
 *
 * The USD estimate uses the live XLM price from PriceContext when available.
 * Falls back to a conservative $0.10 / XLM if prices haven't loaded yet.
 */
export function useGasEstimator() {
  const priceCtx = useContext(PriceContext)

  const estimateGas = useCallback(async (
    walletAddress: string,
    contractMethod: string,
    args: ReturnType<typeof nativeToScVal>[],
  ): Promise<GasEstimate> => {
    try {
      const rpc = getRpc()
      const contract = new Contract(CONFIG.CONTRACT_ID)

      // Get the account for building the transaction
      let account
      try {
        account = await rpc.getAccount(walletAddress)
      } catch {
        // Fallback for simulation if account not found on-chain
        const { Account } = await import('@stellar/stellar-sdk')
        account = new Account(walletAddress, '0') as any
      }

      // Build unsigned transaction
      const tx = new TransactionBuilder(account, {
        fee: BASE_FEE,
        networkPassphrase: CONFIG.NETWORK_PASSPHRASE,
      })
        .addOperation(contract.call(contractMethod, ...args))
        .setTimeout(30)
        .build()

      // Simulate to get resource requirements
      const sim = await rpc.simulateTransaction(tx)

      // Check for errors
      const { Api: StellarRpcApi } = await import('@stellar/stellar-sdk/rpc')
      if (StellarRpcApi.isSimulationError(sim)) {
        return {
          success: false,
          error: sim.error ?? 'Simulation failed',
        }
      }

      if (!sim.result) {
        return { success: false, error: 'No simulation result' }
      }

      // ----------------------------------------------------------------
      // Extract the resource fee from the simulation response.
      // sim.minResourceFee is the actual Soroban resource fee (stroops).
      // We add BASE_FEE (the inclusion fee) on top.
      // ----------------------------------------------------------------
      const inclusionFee  = Number(BASE_FEE)           // 100 stroops per op
      const resourceFee   = sim.minResourceFee ? Number(sim.minResourceFee) : inclusionFee * 10

      // The Soroban resource fee breaks down into execution (~50%) and storage (~40%),
      // with the remainder (~10%) covering event and return-value fees.
      const executionCost = Math.round(resourceFee * 0.50)
      const storageCost   = Math.round(resourceFee * 0.40)
      const totalCost     = inclusionFee + resourceFee

      // ----------------------------------------------------------------
      // USD conversion — use live XLM price when available.
      // ----------------------------------------------------------------
      const xlmPrice   = priceCtx?.getPrice('native')?.usd ?? 0.10 // fallback: $0.10/XLM
      const xlmAmount  = totalCost / STROOPS_PER_XLM
      const totalInUsd = xlmAmount * xlmPrice

      return {
        success: true,
        breakdown: {
          baseFee: inclusionFee,
          executionCost,
          storageCost,
          totalCost,
          totalCostInUsd: totalInUsd,
        },
        stroopsPerUnit: STROOPS_PER_XLM,
      }
    } catch (e) {
      const msg = e instanceof Error ? e.message : 'Unknown error'
      return {
        success: false,
        error: `Gas estimation failed: ${msg}`,
      }
    }
  }, [priceCtx])

  return { estimateGas }
}
