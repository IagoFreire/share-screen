import { describe, expect, test } from "vitest";
import { createMembership } from "../auth/membership.js";
import { createLolHub, type LolPeer } from "./lolHub.js";

const encode = (message: unknown) => new TextEncoder().encode(JSON.stringify(message));

function peer() {
  const received: { kind: string }[] = [];
  const connection: LolPeer = { send: (data) => received.push(JSON.parse(new TextDecoder().decode(data))) };
  return { connection, received };
}

function setup() {
  const hub = createLolHub((session) => (session.startsWith("ok-") ? session.slice(3) : null));
  const join = (role: "host" | "remote", session: string) => {
    const joined = peer();
    hub.handleMessage(joined.connection, encode({ kind: "hello", role, session }));
    return joined;
  };
  return { hub, join };
}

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
