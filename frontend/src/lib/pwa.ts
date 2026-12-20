// ============================================================
//  PWA registration + connectivity (issue #1137)
// ============================================================

export interface PwaRegistrationResult {
  registered: boolean
  reason?: 'unsupported' | 'not-production' | 'error'
}

/**
 * Register the service worker that provides the offline app shell.
 * Only in production builds: a dev service worker would cache stale
 * modules and confuse hot-module replacement.
 */
export async function registerServiceWorker(
  nav: Navigator | undefined = typeof navigator !== 'undefined' ? navigator : undefined,
  isProduction: boolean = import.meta.env.PROD,
): Promise<PwaRegistrationResult> {
  if (!isProduction) return { registered: false, reason: 'not-production' }
  if (!nav || !('serviceWorker' in nav)) return { registered: false, reason: 'unsupported' }
  try {
    await nav.serviceWorker.register('/sw.js', { scope: '/' })
    return { registered: true }
  } catch {
    return { registered: false, reason: 'error' }
  }
}

/** Subscribe to online/offline transitions; returns an unsubscribe fn. */
export function onConnectivityChange(
  listener: (online: boolean) => void,
  target: Window | undefined = typeof window !== 'undefined' ? window : undefined,
): () => void {
  if (!target) return () => undefined
  const online = () => listener(true)
  const offline = () => listener(false)
  target.addEventListener('online', online)
  target.addEventListener('offline', offline)
  return () => {
    target.removeEventListener('online', online)
    target.removeEventListener('offline', offline)
  }
}

export function isOnline(nav: Navigator | undefined = typeof navigator !== 'undefined' ? navigator : undefined): boolean {
  return nav?.onLine ?? true
}
