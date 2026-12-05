import { describe, expect, test } from "vitest";
import { createLiveAlerts, REPEAT_WINDOW_MS, type LiveAlertsDeps } from "./liveAlerts";
import type { PushNotice } from "./matchPush";

const ROOM = "111111111111111111";
const GUILD = "222222222222222222";
const PRESENTER = "333333333333333333";
const MEMBER = "444444444444444444";
const STRANGER = "555555555555555555";

function setup(overrides: Partial<LiveAlertsDeps> = {}) {
  const sent: { userId: string; notice: PushNotice }[] = [];
  let now = 1_000_000;
  const alerts = createLiveAlerts({
    push: {
      subscribers: async () => [PRESENTER, MEMBER, STRANGER],
      notify: async (userId, notice) => void sent.push({ userId, notice }),
    },
    membership: {
      channelGuild: async (channelId) => (channelId === ROOM ? GUILD : null),
      isMember: async (guildId, userId) => guildId === GUILD && userId !== STRANGER,
    },
    names: async () => ({ presenter: "Fulano", guild: "Servidor", channel: "geral" }),
    now: () => now,
    ...overrides,
  });
  return { alerts, sent, advance: (ms: number) => (now += ms) };
}

describe("live alerts", () => {
  test("tells the server's members, not the presenter nor outsiders", async () => {
    const { alerts, sent } = setup();

    await alerts.liveStarted(ROOM, PRESENTER);

    expect(sent.map((entry) => entry.userId)).toEqual([MEMBER]);
    expect(sent[0].notice).toMatchObject({ title: "Fulano está ao vivo", body: "Servidor · #geral", url: "/mobile" });
  });

  test("doesn't ring again when the same live comes back soon, but does later", async () => {
    const { alerts, sent, advance } = setup();

    await alerts.liveStarted(ROOM, PRESENTER);
    advance(REPEAT_WINDOW_MS - 1);
    await alerts.liveStarted(ROOM, PRESENTER);
    expect(sent).toHaveLength(1);

    advance(1);
    await alerts.liveStarted(ROOM, PRESENTER);
    expect(sent).toHaveLength(2);
  });

  test("says nothing for a channel the bot can't place in a server", async () => {
    const { alerts, sent } = setup();

    await alerts.liveStarted("999999999999999999", PRESENTER);

    expect(sent).toHaveLength(0);
  });

  test("skips the lookups when nobody has notifications on", async () => {
    let looked = false;
    const { alerts, sent } = setup({
      push: { subscribers: async () => [PRESENTER], notify: async () => undefined },
      names: async () => {
        looked = true;
        return { presenter: null, guild: null, channel: null };
      },
    });

    await alerts.liveStarted(ROOM, PRESENTER);

    expect(sent).toHaveLength(0);
    expect(looked).toBe(false);
  });
});
