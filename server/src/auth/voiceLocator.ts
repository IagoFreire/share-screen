import type { VoiceLocation } from "@screenshare-bot/shared";

/**
 * Finds which voice channel a user is sitting in, using only the bot token's REST
 * access -- the bot never holds a gateway connection, so there is no live voice-state
 * cache to read from. Discord has no "where is this user" endpoint either; the only way
 * is asking each guild the bot shares with them. The bot is in a handful of guilds, so
 * that loop stays small, and both caches below keep the desktop app's polling from
 * turning into a rate-limit problem.
 */

/** The bot's guild list barely changes; re-reading it every poll would waste requests. */
const BOT_GUILDS_TTL_MS = 5 * 60 * 1000;
/** Absorbs bursts (several windows, focus + interval) without hiding a channel switch for long. */
const USER_RESULT_TTL_MS = 5 * 1000;
/**
 * A fresh lookup (the window came back into focus: the user probably just joined a
 * channel) skips the cache above, but never asks Discord more than once a second.
 */
const FRESH_FLOOR_MS = 1000;
/** A rate limit this short is waited out once; a longer one fails the lookup (503). */
const MAX_RATE_LIMIT_WAIT_MS = 2000;

const HTTP_OK = 200;
const HTTP_NOT_FOUND = 404;
const HTTP_TOO_MANY_REQUESTS = 429;
const MS_PER_SECOND = 1000;

export interface VoiceLocatorDeps {
  /** GET against the Discord API with the bot token; `path` starts after /api/v10. A 429 carries its JSON body. */
  fetchJson(path: string): Promise<{ status: number; body: unknown }>;
  now(): number;
  resolveChannelName(channelId: string): Promise<string | null>;
  /** Defaults to a timer; tests pass a fake clock. */
  wait?(ms: number): Promise<void>;
}

/** The lookup itself failed (rate limit, missing permission, Discord down) -- not "not in voice". */
export class VoiceLookupError extends Error {}

interface BotGuild {
  id: string;
  name: string;
  icon: string | null;
}

export interface LocateOptions {
  /** Skip a cached answer older than FRESH_FLOOR_MS. */
  fresh?: boolean;
}

export interface VoiceLocator {
  locate(userId: string, options?: LocateOptions): Promise<VoiceLocation | null>;
}

/** Discord's `retry_after` (seconds) in ms, or null when it can't be read. */
function retryAfterMs(body: unknown): number | null {
  const seconds = (body as { retry_after?: unknown } | null)?.retry_after;
  return typeof seconds === "number" && seconds >= 0 ? Math.ceil(seconds * MS_PER_SECOND) : null;
}

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export function createVoiceLocator(deps: VoiceLocatorDeps): VoiceLocator {
  const wait = deps.wait ?? sleep;
  let botGuilds: { guilds: BotGuild[]; fetchedAt: number } | null = null;
  const userResults = new Map<string, { location: VoiceLocation | null; fetchedAt: number }>();
  const inFlight = new Map<string, Promise<VoiceLocation | null>>();
  /** Where each user was last found: asked first, so the usual poll is one request. */
  const lastGuild = new Map<string, string>();

  /** One GET, waiting out a short rate limit once instead of failing the whole lookup. */
  async function fetchPatiently(path: string): Promise<{ status: number; body: unknown }> {
    const response = await deps.fetchJson(path);
    if (response.status !== HTTP_TOO_MANY_REQUESTS) return response;
    const delay = retryAfterMs(response.body);
    if (delay === null || delay > MAX_RATE_LIMIT_WAIT_MS) return response;
    await wait(delay);
    return deps.fetchJson(path);
  }

  async function getBotGuilds(): Promise<BotGuild[]> {
    if (botGuilds && deps.now() - botGuilds.fetchedAt < BOT_GUILDS_TTL_MS) return botGuilds.guilds;

    const response = await fetchPatiently("/users/@me/guilds");
    if (response.status !== HTTP_OK || !Array.isArray(response.body)) {
      throw new VoiceLookupError(`Bot guild list failed with HTTP ${response.status}.`);
    }
    botGuilds = { guilds: response.body as BotGuild[], fetchedAt: deps.now() };
    return botGuilds.guilds;
  }

  /** The bot's guilds, the one the user was last found in first. */
  function inAskingOrder(guilds: BotGuild[], userId: string): BotGuild[] {
    const last = lastGuild.get(userId);
    const first = guilds.filter((guild) => guild.id === last);
    return [...first, ...guilds.filter((guild) => guild.id !== last)];
  }

  async function lookUp(userId: string): Promise<VoiceLocation | null> {
    for (const guild of inAskingOrder(await getBotGuilds(), userId)) {
      const response = await fetchPatiently(`/guilds/${guild.id}/voice-states/${userId}`);
      if (response.status === HTTP_NOT_FOUND) continue;
      if (response.status !== HTTP_OK) {
        throw new VoiceLookupError(`Voice state lookup in guild ${guild.id} failed with HTTP ${response.status}.`);
      }

      const channelId = (response.body as { channel_id?: string | null }).channel_id;
      if (!channelId) continue;
      lastGuild.set(userId, guild.id);
      return {
        guildId: guild.id,
        guildName: guild.name ?? null,
        guildIconUrl: guild.icon ? `https://cdn.discordapp.com/icons/${guild.id}/${guild.icon}.png?size=64` : null,
        channelId,
        channelName: await deps.resolveChannelName(channelId),
      };
    }
    return null;
  }

  return {
    async locate(userId, options = {}) {
      const maxAge = options.fresh ? FRESH_FLOOR_MS : USER_RESULT_TTL_MS;
      const cached = userResults.get(userId);
      if (cached && deps.now() - cached.fetchedAt < maxAge) return cached.location;

      // Focus + interval, or two windows, asking at once share one walk over the guilds.
      const pending = inFlight.get(userId);
      if (pending) return pending;

      const request = lookUp(userId)
        .then((location) => {
          userResults.set(userId, { location, fetchedAt: deps.now() });
          return location;
        })
        .finally(() => inFlight.delete(userId));
      inFlight.set(userId, request);
      return request;
    },
  };
}
