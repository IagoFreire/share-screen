import { config } from "../config.js";

/**
 * "Is this person a member of the Discord server this channel belongs to?" -- what lets
 * someone watch a live without being in the call. Both facts come from Discord through
 * the bot, never from the client, and anything unclear counts as no.
 */

const DISCORD_API_BASE = "https://discord.com/api/v10";
/** Ids are interpolated into a URL sent with the bot token; see discordNames.ts. */
const SNOWFLAKE = /^\d{15,25}$/;
/** A channel never moves between servers. */
const CHANNEL_TTL_MS = 60 * 60 * 1000;
/** Short, so leaving or being removed from a server soon takes the access away. */
const MEMBER_TTL_MS = 2 * 60 * 1000;

export interface MembershipDeps {
  fetchJson(apiPath: string): Promise<{ status: number; body: unknown }>;
  now(): number;
}

export interface Membership {
  /** Null when the channel doesn't exist or the bot can't see it. */
  channelGuild(channelId: string): Promise<string | null>;
  isMember(guildId: string, userId: string): Promise<boolean>;
}

export function createMembership(deps: MembershipDeps): Membership {
  const channels = new Map<string, { value: string; expiresAt: number }>();
  const members = new Map<string, { value: boolean; expiresAt: number }>();

  return {
    async channelGuild(channelId) {
      if (!SNOWFLAKE.test(channelId)) return null;
      const cached = channels.get(channelId);
      if (cached && deps.now() < cached.expiresAt) return cached.value;

      const response = await deps.fetchJson(`/channels/${channelId}`);
      const guildId = response.status === 200 ? (response.body as { guild_id?: unknown }).guild_id : null;
      if (typeof guildId !== "string") return null;
      channels.set(channelId, { value: guildId, expiresAt: deps.now() + CHANNEL_TTL_MS });
      return guildId;
    },

    async isMember(guildId, userId) {
      if (!SNOWFLAKE.test(guildId) || !SNOWFLAKE.test(userId)) return false;
      const key = `${guildId}:${userId}`;
      const cached = members.get(key);
      if (cached && deps.now() < cached.expiresAt) return cached.value;

      const response = await deps.fetchJson(`/guilds/${guildId}/members/${userId}`);
      // Rate limits and outages are not an answer, so they aren't remembered as one.
      if (response.status !== 200 && response.status !== 404) return false;
      const value = response.status === 200;
      members.set(key, { value, expiresAt: deps.now() + MEMBER_TTL_MS });
      return value;
    },
  };
}

/** The relay's instance. Without a bot token, or when Discord is unreachable, it says no. */
export const membership = createMembership({
  now: Date.now,
  async fetchJson(apiPath) {
    if (!config.discordBotToken) return { status: 0, body: null };
    try {
      const response = await fetch(`${DISCORD_API_BASE}${apiPath}`, {
        headers: { Authorization: `Bot ${config.discordBotToken}` },
      });
      return { status: response.status, body: response.ok ? await response.json() : null };
    } catch (error) {
      console.warn(`Discord lookup ${apiPath} errored.`, error);
      return { status: 0, body: null };
    }
  },
});
