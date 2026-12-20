import { describe, it, expect, vi } from 'vitest'
import { registerServiceWorker, onConnectivityChange } from '../lib/pwa'

describe('PWA registration (#1137)', () => {
  it('registers the service worker in production', async () => {
    const register = vi.fn(async () => ({}))
    const nav = { serviceWorker: { register } } as unknown as Navigator
    await expect(registerServiceWorker(nav, true)).resolves.toEqual({ registered: true })
    expect(register).toHaveBeenCalledWith('/sw.js', { scope: '/' })
  })

  it('does not register outside production or without support', async () => {
    const register = vi.fn(async () => ({}))
    const nav = { serviceWorker: { register } } as unknown as Navigator
    await expect(registerServiceWorker(nav, false))
      .resolves.toEqual({ registered: false, reason: 'not-production' })
    await expect(registerServiceWorker({} as Navigator, true))
      .resolves.toEqual({ registered: false, reason: 'unsupported' })
    expect(register).not.toHaveBeenCalled()
  })

  it('reports registration failure instead of throwing', async () => {
    const nav = {
      serviceWorker: { register: vi.fn(async () => { throw new Error('nope') }) },
    } as unknown as Navigator
    await expect(registerServiceWorker(nav, true))
      .resolves.toEqual({ registered: false, reason: 'error' })
  })

  it('forwards connectivity changes and unsubscribes', () => {
    const listeners = new Map<string, () => void>()
    const target = {
      addEventListener: (name: string, fn: () => void) => listeners.set(name, fn),
      removeEventListener: (name: string) => listeners.delete(name),
    } as unknown as Window
    const seen: boolean[] = []
    const unsubscribe = onConnectivityChange((online) => seen.push(online), target)
    listeners.get('offline')?.()
    listeners.get('online')?.()
    unsubscribe()
    expect(seen).toEqual([false, true])
    expect(listeners.size).toBe(0)
  })
})
