import { describe, expect, test } from "vitest";
import { createMembership } from "../auth/membership.js";
import { createChampionRoles, parseChampionRates } from "./championRoles.js";
import { createLolHub, type LolPeer } from "./lolHub.js";

const encode = (message: unknown) => new TextEncoder().encode(JSON.stringify(message));

function peer() {
  const received: { kind: string }[] = [];
  const connection: LolPeer = { send: (data) => received.push(JSON.parse(new TextDecoder().decode(data))) };
  return { connection, received };
}

function setup() {
  const matchesFound: string[] = [];
  const hub = createLolHub(
    (session) => (session.startsWith("ok-") ? session.slice(3) : null),
    (userId) => matchesFound.push(userId),
  );
  const join = (role: "host" | "remote", session: string) => {
    const joined = peer();
    hub.handleMessage(joined.connection, encode({ kind: "hello", role, session }));
    return joined;
  };
  return { hub, join, matchesFound };
}

const lolState = (readyCheck: { response: string } | null) => ({
  clientOpen: true,
  phase: readyCheck ? "ReadyCheck" : "Matchmaking",
  autoAccept: false,
  readyCheck,
  champSelect: null,
  runePages: [],
});
const history = {
  account: { gameName: "Exemplo", tagLine: "BR1", region: "br", profileIconId: 1, level: 30 },
  matches: [],
  updatedAt: 1,
};

describe("lol hub", () => {
  test("delivers a command only to the same account's PC", () => {
    const { hub, join } = setup();
    const mine = join("host", "ok-alice");
    const other = join("host", "ok-bob");
    const phone = join("remote", "ok-alice");

    hub.handleMessage(phone.connection, encode({ kind: "command", command: { kind: "accept" } }));

    expect(mine.received).toContainEqual({ kind: "command", command: { kind: "accept" } });
    expect(other.received).toEqual([]);
  });

  test("ignores commands from a connection with a bad session", () => {
    const { hub, join } = setup();
    const host = join("host", "ok-alice");
    const intruder = join("remote", "forged");

    hub.handleMessage(intruder.connection, encode({ kind: "command", command: { kind: "accept" } }));

    expect(intruder.received).toEqual([{ kind: "unauthorized" }]);
    expect(host.received).toEqual([]);
  });

  test("tells the phone when the PC leaves", () => {
    const { hub, join } = setup();
    const host = join("host", "ok-alice");
    const phone = join("remote", "ok-alice");

    hub.handleClose(host.connection);

    expect(phone.received.at(-1)).toEqual({ kind: "host", online: false });
  });

  test("keeps the match history for a phone that opens after the PC left", () => {
    const { hub, join } = setup();
    const host = join("host", "ok-alice");
    hub.handleMessage(host.connection, encode({ kind: "history", history }));
    hub.handleClose(host.connection);

    const phone = join("remote", "ok-alice");
    const stranger = join("remote", "ok-bob");

    expect(phone.received).toContainEqual({ kind: "history", history });
    expect(stranger.received).not.toContainEqual(expect.objectContaining({ kind: "history" }));
  });

  test("reports a match found once, until it is answered", () => {
    const { hub, join, matchesFound } = setup();
    const host = join("host", "ok-alice");
    const report = (readyCheck: { response: string } | null) =>
      hub.handleMessage(host.connection, encode({ kind: "state", state: lolState(readyCheck) }));

    report(null);
    report({ response: "None" });
    report({ response: "None" });
    report({ response: "Accepted" });
    report(null);
    report({ response: "None" });

    expect(matchesFound).toEqual(["alice", "alice"]);
  });
});

describe("membership", () => {
  const GUILD = "111111111111111111";
  const USER = "222222222222222222";

  test("says no, without caching, when Discord can't answer", async () => {
    const statuses = [429, 200];
    const membership = createMembership({
      now: () => 0,
      fetchJson: async () => ({ status: statuses.shift()!, body: {} }),
    });

    expect(await membership.isMember(GUILD, USER)).toBe(false);
    expect(await membership.isMember(GUILD, USER)).toBe(true);
  });

  test("never puts a crafted id into a Discord URL", async () => {
    let calls = 0;
    const membership = createMembership({
      now: () => 0,
      fetchJson: async () => {
        calls++;
        return { status: 200, body: {} };
      },
    });

    expect(await membership.channelGuild("1/../../guilds/2")).toBeNull();
    expect(await membership.isMember(GUILD, "../x")).toBe(false);
    expect(calls).toBe(0);
  });
});

describe("champion lanes", () => {
  test("keeps the lanes a champion is played in and drops malformed entries", () => {
    const roles = parseChampionRates({
      data: {
        "103": { TOP: { playRate: 0 }, MIDDLE: { playRate: 3.6 }, UTILITY: { playRate: 0.2 } },
        "../x": { TOP: { playRate: 1 } },
        "1": { TOP: { playRate: "lots" } },
      },
    });

    expect(roles).toEqual({ "103": ["MIDDLE", "UTILITY"] });
  });

  test("fetches once a day and keeps the last good copy when the source fails", async () => {
    let time = 0;
    const answers: unknown[] = [{ data: { "1": { MIDDLE: { playRate: 1 } } } }, new Error("down")];
    let calls = 0;
    const get = createChampionRoles({
      now: () => time,
      fetchJson: async () => {
        calls++;
        const answer = answers.shift();
        if (answer instanceof Error) throw answer;
        return answer;
      },
    });

    expect(await get()).toEqual({ "1": ["MIDDLE"] });
    await get();
    expect(calls).toBe(1);

    time += 25 * 60 * 60 * 1000;
    expect(await get()).toEqual({ "1": ["MIDDLE"] });
    expect(calls).toBe(2);
  });
});
