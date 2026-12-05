import { resolveChannelName, resolveGuildName, resolveUserName } from "../auth/discordNames.js";
import { membership, type Membership } from "../auth/membership.js";
import { matchPush, type MatchPush, type PushNotice } from "./matchPush.js";

/**
 * "Fulano está ao vivo": when someone starts a live in a channel, every phone with
 * notifications on whose owner belongs to that Discord server hears about it, except
 * the presenter's own. A live that drops and comes back soon after doesn't ring again.
 */

/** Same presenter in the same channel within this long: a reconnect, not a new live. */
export const REPEAT_WINDOW_MS = 10 * 60 * 1000;
/** A live lasts a while: a phone that was offline still gets the notice within this. */
const LIVE_NOTICE_TTL_SECONDS = 10 * 60;

export interface LiveNames {
  presenter: string | null;
  guild: string | null;
  channel: string | null;
}

export interface LiveAlertsDeps {
  push: Pick<MatchPush, "subscribers" | "notify">;
  membership: Pick<Membership, "channelGuild" | "isMember">;
  names(roomId: string, guildId: string, presenterId: string): Promise<LiveNames>;
  now(): number;
}

export interface LiveAlerts {
  liveStarted(roomId: string, presenterId: string): Promise<void>;
}

export function liveStartedNotice(roomId: string, names: LiveNames): PushNotice {
  return {
    title: `${names.presenter ?? "Alguém"} está ao vivo`,
    body: `${names.guild ?? "Servidor"} · #${names.channel ?? "canal"}`,
    tag: `live-${roomId}`,
    url: "/mobile",
    ttl: LIVE_NOTICE_TTL_SECONDS,
  };
}

export function createLiveAlerts(deps: LiveAlertsDeps): LiveAlerts {
  const lastAlert = new Map<string, number>();

  function isRepeat(key: string): boolean {
    const now = deps.now();
    for (const [old, at] of lastAlert) if (now - at >= REPEAT_WINDOW_MS) lastAlert.delete(old);
    if (lastAlert.has(key)) return true;
    lastAlert.set(key, now);
    return false;
  }

  return {
    async liveStarted(roomId, presenterId) {
      if (isRepeat(`${roomId}:${presenterId}`)) return;
      const subscribers = (await deps.push.subscribers()).filter((userId) => userId !== presenterId);
      if (subscribers.length === 0) return;
      const guildId = await deps.membership.channelGuild(roomId);
      if (!guildId) return;
      const members = await Promise.all(
        subscribers.map(async (userId) => ((await deps.membership.isMember(guildId, userId)) ? userId : null)),
      );
      const recipients = members.filter((userId): userId is string => userId !== null);
      if (recipients.length === 0) return;
      const notice = liveStartedNotice(roomId, await deps.names(roomId, guildId, presenterId));
      await Promise.all(recipients.map((userId) => deps.push.notify(userId, notice)));
    },
  };
}

/** The relay's instance: the saved subscriptions, the bot's view of who is in which server. */
export const liveAlerts = createLiveAlerts({
  push: matchPush,
  membership,
  async names(roomId, guildId, presenterId) {
    const [presenter, guild, channel] = await Promise.all([
      resolveUserName(presenterId),
      resolveGuildName(guildId),
      resolveChannelName(roomId),
    ]);
    return { presenter, guild, channel };
  },
  now: Date.now,
});
