/**
 * Keeps the phone app on the relay's latest build. An installed app can stay open for
 * days, so it asks the relay which build is current whenever it comes back on screen
 * (and every few minutes while open) and reloads itself when that changed. It never
 * reloads in the middle of something: a live being watched, a rune page being edited.
 */

export const APP_VERSION = __APP_VERSION__;

const CHECK_EVERY_MS = 3 * 60 * 1000;
/** The version the last automatic reload went for (see check()). */
const RELOADED_FOR_KEY = "janja.mobile.reloadedFor";

async function currentVersion(): Promise<string | null> {
  try {
    const response = await fetch(`/version.json?t=${Date.now()}`, { cache: "no-store" });
    if (!response.ok) return null;
    const body = (await response.json()) as { version?: unknown };
    return typeof body.version === "string" ? body.version : null;
  } catch {
    return null;
  }
}

/** `isBusy` says whether a reload now would cut something off. */
export function watchForUpdates(isBusy: () => boolean): void {
  let outdated = false;

  let latest: string | null = null;

  async function check(): Promise<void> {
    if (!outdated) {
      latest = await currentVersion();
      outdated = latest !== null && latest !== APP_VERSION;
    }
    if (!outdated || isBusy() || !latest) return;
    // Once per new version: if the reload still brings this same old page (say the
    // relay is halfway through a build), reloading again would only loop.
    if (sessionStorage.getItem(RELOADED_FOR_KEY) === latest) return;
    sessionStorage.setItem(RELOADED_FOR_KEY, latest);
    location.reload();
  }

  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") void check();
  });
  setInterval(() => void check(), CHECK_EVERY_MS);
  void check();
}

/** Drops everything the browser kept for this site (service worker and its caches), then reloads. */
export async function clearCacheAndReload(): Promise<void> {
  try {
    const registrations = (await navigator.serviceWorker?.getRegistrations()) ?? [];
    await Promise.all(registrations.map((registration) => registration.unregister()));
    const keys = (await globalThis.caches?.keys()) ?? [];
    await Promise.all(keys.map((key) => caches.delete(key)));
  } finally {
    // The query skips any copy of the page itself the browser may still hold.
    location.replace(`${location.pathname}?v=${Date.now()}`);
  }
}
