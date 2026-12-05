/**
 * "Partida encontrada" and "Fulano está ao vivo" notifications while the app is closed
 * (Web Push, sent by the relay when the PC finds a match or someone in one of the user's
 * servers starts a live). On iPhone this only exists for the app added to the Home
 * Screen (iOS 16.4+), and the permission must be asked straight from a tap.
 */

export type MatchAlertsState = "on" | "off" | "denied" | "needs-install" | "unsupported";

const isIos = () => /iPhone|iPad|iPod/.test(navigator.userAgent);
const isInstalled = () =>
  window.matchMedia("(display-mode: standalone)").matches || (navigator as { standalone?: boolean }).standalone === true;

function supported(): boolean {
  return "serviceWorker" in navigator && "PushManager" in window && "Notification" in window;
}

async function currentSubscription(): Promise<PushSubscription | null> {
  const registration = await navigator.serviceWorker.ready;
  return registration.pushManager.getSubscription();
}

export async function readMatchAlerts(): Promise<MatchAlertsState> {
  if (!supported()) return isIos() && !isInstalled() ? "needs-install" : "unsupported";
  if (Notification.permission === "denied") return "denied";
  if (Notification.permission !== "granted") return "off";
  return (await currentSubscription()) ? "on" : "off";
}

/** The relay's VAPID public key, base64url, as the bytes PushManager wants. */
function keyBytes(base64url: string): ArrayBuffer {
  const base64 = base64url.replace(/-/g, "+").replace(/_/g, "/").padEnd(Math.ceil(base64url.length / 4) * 4, "=");
  return Uint8Array.from(atob(base64), (char) => char.charCodeAt(0)).buffer;
}

async function post(path: string, session: string, body: unknown): Promise<void> {
  const response = await fetch(`/api/mobile/push/${path}`, {
    method: "POST",
    headers: { "Content-Type": "application/json", Authorization: `Bearer ${session}` },
    body: JSON.stringify(body),
  });
  if (!response.ok) throw new Error(`O servidor recusou (HTTP ${response.status}).`);
}

/** Call straight from the tap: iOS only shows the permission prompt for a user gesture. */
export async function enableMatchAlerts(session: string): Promise<MatchAlertsState> {
  const permission = await Notification.requestPermission();
  if (permission !== "granted") return permission === "denied" ? "denied" : "off";
  const response = await fetch("/api/mobile/push/key");
  if (!response.ok) throw new Error("O servidor não tem notificações configuradas.");
  const { publicKey } = (await response.json()) as { publicKey: string };
  const registration = await navigator.serviceWorker.ready;
  const subscription =
    (await registration.pushManager.getSubscription()) ??
    (await registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: keyBytes(publicKey) }));
  await post("subscribe", session, { subscription: subscription.toJSON() });
  return "on";
}

export async function disableMatchAlerts(session: string): Promise<MatchAlertsState> {
  const subscription = await currentSubscription();
  if (subscription) {
    await post("unsubscribe", session, { endpoint: subscription.endpoint }).catch(() => undefined);
    await subscription.unsubscribe();
  }
  return "off";
}

/** Tells the relay again about a subscription it may have lost (a new server, a cleared file). */
export async function resyncMatchAlerts(session: string): Promise<void> {
  if (!supported() || Notification.permission !== "granted") return;
  const subscription = await currentSubscription();
  if (subscription) await post("subscribe", session, { subscription: subscription.toJSON() });
}
