// Only here so the phone can install the app. Nothing is cached: the page is useless
// without the relay, and a stale copy would speak an old protocol to it.
self.addEventListener("fetch", () => {});
