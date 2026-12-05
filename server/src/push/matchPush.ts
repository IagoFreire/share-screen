import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import * as webpush from "web-push";
import { config } from "../config.js";

/**
 * Web Push for the phone app: "Partida encontrada!" and "Fulano está ao vivo" on a phone
 * whose app is closed. The phone subscribes with its browser's push service (Apple's,
 * Google's...); the relay keeps those subscriptions per Discord account, with its own
 * VAPID key pair, in one JSON file.
 */

export interface PushSubscriptionData {
  endpoint: string;
  keys: { p256dh: string; auth: string };
}

interface PushFile {
  vapid: { publicKey: string; privateKey: string };
  subscriptions: Record<string, PushSubscriptionData[]>;
}

export interface PushNotice {
  title: string;
  body: string;
  /** A newer notice with the same tag replaces the older one. */
  tag: string;
  url: string;
  /** How long a push service keeps trying a phone that is offline; matches are short. */
  ttl?: number;
}

export interface MatchPush {
  publicKey(): Promise<string>;
  /** False when `raw` isn't a subscription from a known push service. */
  subscribe(userId: string, raw: unknown): Promise<boolean>;
  unsubscribe(userId: string, endpoint: string): Promise<void>;
  /** Everyone with at least one phone subscribed. */
  subscribers(): Promise<string[]>;
  notify(userId: string, notice: PushNotice): Promise<void>;
}

/** Push services of the browsers that run the app. Only these get requests from the relay. */
const PUSH_HOSTS = [/\.push\.apple\.com$/, /^fcm\.googleapis\.com$/, /\.notify\.windows\.com$/, /\.mozilla\.com$/];
const MAX_PER_USER = 10;
const KEY_PATTERN = /^[A-Za-z0-9_-]{16,128}={0,2}$/;
/** A match found is answered within seconds: there's no point delivering it later. */
const TTL_SECONDS = 30;
const GONE = new Set([404, 410]);

export function parseSubscription(raw: unknown): PushSubscriptionData | null {
  if (typeof raw !== "object" || raw === null) return null;
  const { endpoint, keys } = raw as { endpoint?: unknown; keys?: { p256dh?: unknown; auth?: unknown } };
  if (typeof endpoint !== "string" || endpoint.length > 1024) return null;
  let url: URL;
  try {
    url = new URL(endpoint);
  } catch {
    return null;
  }
  if (url.protocol !== "https:" || !PUSH_HOSTS.some((host) => host.test(url.hostname))) return null;
  const p256dh = keys?.p256dh;
  const auth = keys?.auth;
  if (typeof p256dh !== "string" || typeof auth !== "string" || !KEY_PATTERN.test(p256dh) || !KEY_PATTERN.test(auth)) {
    return null;
  }
  return { endpoint, keys: { p256dh, auth } };
}

export interface MatchPushDeps {
  filePath: string;
  /** Who runs the relay, for push services: an https URL or a mailto:. */
  subject: string;
  send?: typeof webpush.sendNotification;
}

export function createMatchPush(deps: MatchPushDeps): MatchPush {
  const send = deps.send ?? webpush.sendNotification.bind(webpush);
  let loaded: Promise<PushFile> | null = null;
  let writes = Promise.resolve();

  async function readOrCreate(): Promise<PushFile> {
    try {
      const saved = JSON.parse(await readFile(deps.filePath, "utf8")) as PushFile;
      if (saved.vapid?.publicKey && saved.vapid.privateKey) {
        return { vapid: saved.vapid, subscriptions: saved.subscriptions ?? {} };
      }
    } catch {
      // No file yet: the first start makes the key pair below.
    }
    const created: PushFile = { vapid: webpush.generateVAPIDKeys(), subscriptions: {} };
    await save(created);
    return created;
  }

  const data = () => (loaded ??= readOrCreate());

  function save(file: PushFile): Promise<void> {
    writes = writes
      .then(async () => {
        await mkdir(path.dirname(deps.filePath), { recursive: true });
        await writeFile(deps.filePath, JSON.stringify(file));
      })
      .catch((error: unknown) => console.error("Saving push subscriptions failed:", error));
    return writes;
  }

  async function update(change: (all: PushFile["subscriptions"]) => PushFile["subscriptions"]): Promise<void> {
    const file = await data();
    file.subscriptions = change(file.subscriptions);
    await save(file);
  }

  const without = (list: PushSubscriptionData[] | undefined, endpoints: string[]) =>
    (list ?? []).filter((entry) => !endpoints.includes(entry.endpoint));

  return {
    async publicKey() {
      return (await data()).vapid.publicKey;
    },

    async subscribe(userId, raw) {
      const subscription = parseSubscription(raw);
      if (!subscription) return false;
      await update((all) => {
        // A phone belongs to whoever subscribed it last.
        const others = Object.fromEntries(
          Object.entries(all).map(([owner, list]) => [owner, without(list, [subscription.endpoint])]),
        );
        return { ...others, [userId]: [...(others[userId] ?? []), subscription].slice(-MAX_PER_USER) };
      });
      return true;
    },

    async unsubscribe(userId, endpoint) {
      await update((all) => ({ ...all, [userId]: without(all[userId], [endpoint]) }));
    },

    async subscribers() {
      const all = (await data()).subscriptions;
      return Object.keys(all).filter((userId) => (all[userId] ?? []).length > 0);
    },

    async notify(userId, notice) {
      const file = await data();
      const targets = file.subscriptions[userId] ?? [];
      if (targets.length === 0) return;
      const options = {
        TTL: notice.ttl ?? TTL_SECONDS,
        urgency: "high" as const,
        topic: notice.tag,
        vapidDetails: { subject: deps.subject, ...file.vapid },
      };
      const gone: string[] = [];
      await Promise.all(
        targets.map(async (target) => {
          try {
            await send(target, JSON.stringify(notice), options);
          } catch (error) {
            const status = (error as { statusCode?: number }).statusCode ?? 0;
            if (GONE.has(status)) gone.push(target.endpoint);
            else console.warn(`Push to ${new URL(target.endpoint).hostname} failed (${status}):`, (error as Error).message);
          }
        }),
      );
      // The phone dropped it (app removed, notifications turned off): stop sending there.
      if (gone.length > 0) await update((all) => ({ ...all, [userId]: without(all[userId], gone) }));
    },
  };
}

/** What the phone shows when the PC finds a match. */
export function matchFoundNotice(autoAccept: boolean): PushNotice {
  return {
    title: "Partida encontrada!",
    body: autoAccept ? "O Janja já aceitou por você." : "Toque para aceitar pelo celular.",
    tag: "match-found",
    url: "/mobile",
  };
}

/** server/data/push.json, beside src and dist; PUSH_DATA_FILE moves it. Keep it out of git. */
const DEFAULT_FILE = fileURLToPath(new URL("../../data/push.json", import.meta.url));

export const matchPush = createMatchPush({
  filePath: process.env.PUSH_DATA_FILE ?? DEFAULT_FILE,
  subject: config.publicOrigin,
});
