/**
 * Which lanes each champion is played in, for the phone's lane filter in champion select.
 * Riot doesn't publish this; Meraki Analytics derives it from ranked games. Their CDN
 * sends no CORS header, so the relay fetches it for the phone and keeps it for a day.
 */

export const LANES = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"] as const;
export type Lane = (typeof LANES)[number];
/** Champion id (as a string, like Data Dragon's key) to the lanes it's played in. */
export type ChampionRoles = Record<string, Lane[]>;

const SOURCE_URL = "https://cdn.merakianalytics.com/riot/lol/resources/latest/en-US/championrates.json";
const TTL_MS = 24 * 60 * 60 * 1000;
/** After a failed fetch, wait this long before asking again. */
const RETRY_MS = 5 * 60 * 1000;
const CHAMPION_ID = /^\d{1,6}$/;

export interface ChampionRolesDeps {
  fetchJson(url: string): Promise<unknown>;
  now(): number;
}

/** Keeps only well-formed entries: a champion id and the lanes with any play rate. */
export function parseChampionRates(body: unknown): ChampionRoles | null {
  const data = (body as { data?: unknown } | null)?.data;
  if (!data || typeof data !== "object") return null;
  const roles: ChampionRoles = {};
  for (const [id, rates] of Object.entries(data)) {
    if (!CHAMPION_ID.test(id) || !rates || typeof rates !== "object") continue;
    const lanes = LANES.filter((lane) => {
      const rate = (rates as Record<string, { playRate?: unknown } | undefined>)[lane]?.playRate;
      return typeof rate === "number" && rate > 0;
    });
    if (lanes.length > 0) roles[id] = lanes;
  }
  return Object.keys(roles).length > 0 ? roles : null;
}

export function createChampionRoles(deps: ChampionRolesDeps): () => Promise<ChampionRoles | null> {
  let cached: ChampionRoles | null = null;
  let nextFetchAt = 0;
  let pending: Promise<ChampionRoles | null> | null = null;

  async function refresh(): Promise<ChampionRoles | null> {
    try {
      const parsed = parseChampionRates(await deps.fetchJson(SOURCE_URL));
      if (parsed) cached = parsed;
      nextFetchAt = deps.now() + (parsed ? TTL_MS : RETRY_MS);
    } catch (error) {
      console.warn("Champion lanes unavailable:", error);
      nextFetchAt = deps.now() + RETRY_MS;
    }
    return cached;
  }

  return () => {
    if (deps.now() < nextFetchAt) return Promise.resolve(cached);
    // One fetch at a time, however many phones ask at once.
    pending ??= refresh().finally(() => {
      pending = null;
    });
    return pending;
  };
}

export const championRoles = createChampionRoles({
  now: Date.now,
  async fetchJson(url) {
    const response = await fetch(url, { signal: AbortSignal.timeout(10_000) });
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    return response.json();
  },
});
