/* SAFE-HAVEN service worker (issue #1137).
 *
 * Strategy:
 * - App shell + static assets: cache-first (hashed by Vite, immutable).
 * - Navigations: network-first, falling back to the cached shell and
 *   finally to /offline.html, so the installed PWA opens offline.
 * - Everything else (RPC, APIs, non-GET): network only. Vault state and
 *   transaction submission must never be served from a cache.
 */
const CACHE = 'safe-haven-v1'
const APP_SHELL = ['/', '/index.html', '/offline.html', '/manifest.webmanifest', '/vault.svg']

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches.open(CACHE).then((cache) => cache.addAll(APP_SHELL)).then(() => self.skipWaiting()),
  )
})

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((key) => key !== CACHE).map((key) => caches.delete(key))))
      .then(() => self.clients.claim()),
  )
})

self.addEventListener('fetch', (event) => {
  const { request } = event
  if (request.method !== 'GET') return
  const url = new URL(request.url)
  if (url.origin !== self.location.origin) return

  if (request.mode === 'navigate') {
    event.respondWith(
      fetch(request)
        .then((response) => {
          const copy = response.clone()
          caches.open(CACHE).then((cache) => cache.put('/index.html', copy))
          return response
        })
        .catch(async () => (await caches.match('/index.html')) || caches.match('/offline.html')),
    )
    return
  }

  if (/\.(?:js|css|svg|png|jpg|jpeg|webp|woff2?)$/.test(url.pathname)) {
    event.respondWith(
      caches.match(request).then((cached) => cached || fetch(request).then((response) => {
        if (response.ok) {
          const copy = response.clone()
          caches.open(CACHE).then((cache) => cache.put(request, copy))
        }
        return response
      })),
    )
  }
})
