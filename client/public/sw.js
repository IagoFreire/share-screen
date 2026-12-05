// Only here so the phone can install the app. Nothing is cached: the page is useless
// without the relay, and a stale copy would speak an old protocol to it. A new copy of
// this file takes over at once and drops any cache an older one may have left.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.map((key) => caches.delete(key))))
      .then(() => self.clients.claim()),
  );
});
self.addEventListener("fetch", () => {});
