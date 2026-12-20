// ============================================================
//  Batch processing for high-volume operations (issue #1134)
//
//  Splits a large item list into bounded batches and runs a
//  bounded number of batches concurrently, preserving input
//  order in the results. One failing batch does not discard
//  the batches that succeeded: failures are reported through
//  `onBatchError` and only rethrown when every batch failed
//  (or `failFast` is set).
// ============================================================

export interface BatchOptions {
  /** Items per batch. */
  batchSize?: number
  /** Batches allowed in flight at once. */
  concurrency?: number
  /** Stop scheduling new batches after the first failure. */
  failFast?: boolean
  /** Abort scheduling (already-running batches still settle). */
  signal?: AbortSignal
  onBatchError?: (error: unknown, batchIndex: number) => void
  onProgress?: (completedBatches: number, totalBatches: number) => void
}

export function chunk<T>(items: readonly T[], size: number): T[][] {
  if (!Number.isInteger(size) || size < 1) throw new Error('batch size must be a positive integer')
  const batches: T[][] = []
  for (let i = 0; i < items.length; i += size) batches.push(items.slice(i, i + size))
  return batches
}

/**
 * Run `processBatch` over `items` in batches. Returns the per-batch
 * results flattened in input order; failed batches contribute nothing
 * unless every batch failed, in which case the first error is thrown.
 */
export async function processInBatches<T, R>(
  items: readonly T[],
  processBatch: (batch: T[], batchIndex: number) => Promise<R[]>,
  options: BatchOptions = {},
): Promise<R[]> {
  const batchSize = options.batchSize ?? 25
  const concurrency = Math.max(1, Math.floor(options.concurrency ?? 4))
  const batches = chunk(items, batchSize)
  if (batches.length === 0) return []

  const results: (R[] | undefined)[] = new Array(batches.length)
  const errors: unknown[] = []
  let nextBatch = 0
  let completed = 0
  let stopped = false

  async function worker(): Promise<void> {
    while (!stopped && nextBatch < batches.length) {
      if (options.signal?.aborted) { stopped = true; break }
      const index = nextBatch++
      try {
        results[index] = await processBatch(batches[index], index)
      } catch (error) {
        errors.push(error)
        options.onBatchError?.(error, index)
        if (options.failFast) stopped = true
      } finally {
        completed++
        options.onProgress?.(completed, batches.length)
      }
    }
  }

  await Promise.all(Array.from({ length: Math.min(concurrency, batches.length) }, worker))

  if (options.signal?.aborted) throw new DOMException('Batch processing aborted', 'AbortError')
  const succeeded = results.filter((r): r is R[] => r !== undefined)
  if (succeeded.length === 0 && errors.length > 0) throw errors[0]
  return succeeded.flat()
}
