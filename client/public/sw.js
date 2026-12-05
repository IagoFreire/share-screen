// Here so the phone can install the app and get "Partida encontrada" and live notifications
// while the app is closed. Nothing is cached: the page is useless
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

// A push from the relay (server/src/push/matchPush.ts): { title, body, tag, url }.
self.addEventListener("push", (event) => {
  let notice = { title: "Janja", body: "", tag: "janja", url: "/mobile" };
  try {
    notice = { ...notice, ...event.data.json() };
  } catch {
    // Not JSON: show the defaults; iOS takes the permission away from pushes that show nothing.
  }
  event.waitUntil(
    self.registration.showNotification(notice.title, {
      body: notice.body,
      tag: notice.tag,
      renotify: true,
      icon: "/janja.png",
      badge: "/janja.png",
      data: { url: notice.url },
    }),
  );
});

// Tapping it brings the app forward (or opens it), where the match found screen waits.
self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const url = new URL(event.notification.data?.url ?? "/mobile", self.location.origin).href;
  event.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((windows) => {
      const open = windows.find((client) => new URL(client.url).pathname.startsWith("/mobile"));
      return open ? open.focus() : self.clients.openWindow(url);
    }),
  );
});
