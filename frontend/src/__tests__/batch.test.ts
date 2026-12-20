import { describe, it, expect, vi } from 'vitest'
import { chunk, processInBatches } from '../lib/batch'

describe('batch processing (#1134)', () => {
  it('chunks into bounded batches', () => {
    expect(chunk([1, 2, 3, 4, 5], 2)).toEqual([[1, 2], [3, 4], [5]])
    expect(() => chunk([1], 0)).toThrow()
  })

  it('preserves input order despite concurrent batches', async () => {
    const items = Array.from({ length: 100 }, (_, i) => i)
    const result = await processInBatches(items, async (batch) => {
      // Later batches finish first; order must still follow the input.
      await new Promise((r) => setTimeout(r, 100 - batch[0]))
      return batch.map((n) => n * 2)
    }, { batchSize: 10, concurrency: 4 })
    expect(result).toEqual(items.map((n) => n * 2))
  })

  it('bounds concurrency', async () => {
    let inFlight = 0
    let maxInFlight = 0
    await processInBatches(Array.from({ length: 50 }, (_, i) => i), async (batch) => {
      inFlight++
      maxInFlight = Math.max(maxInFlight, inFlight)
      await new Promise((r) => setTimeout(r, 5))
      inFlight--
      return batch
    }, { batchSize: 5, concurrency: 3 })
    expect(maxInFlight).toBeLessThanOrEqual(3)
  })

  it('keeps successful batches when one batch fails', async () => {
    const onBatchError = vi.fn()
    const result = await processInBatches([1, 2, 3, 4, 5, 6], async (batch) => {
      if (batch.includes(3)) throw new Error('rpc down')
      return batch
    }, { batchSize: 2, concurrency: 2, onBatchError })
    expect(result).toEqual([1, 2, 5, 6])
    expect(onBatchError).toHaveBeenCalledTimes(1)
  })

  it('throws when every batch fails and reports progress', async () => {
    const onProgress = vi.fn()
    await expect(processInBatches([1, 2], async () => { throw new Error('down') },
      { batchSize: 1, onProgress })).rejects.toThrow('down')
    expect(onProgress).toHaveBeenLastCalledWith(2, 2)
  })

  it('returns empty for empty input without calling the processor', async () => {
    const process = vi.fn(async (batch: number[]) => batch)
    await expect(processInBatches([], process)).resolves.toEqual([])
    expect(process).not.toHaveBeenCalled()
  })
})
