import { describe, expect, it } from "vitest";
import type { ControlMessage } from "@screenshare-bot/shared";
import type { Requester } from "./remoteControl.js";
import { createRemoteControlRelay, type RemoteControlPorts } from "./remoteControlRelay.js";
import { Room } from "./room.js";

type Conn = string;
const SLOT = 0;

function harness() {
  const sent: Array<[Conn, ControlMessage]> = [];
  const timers: Array<() => void> = [];
  let clock = 0;
  const viewers = new Map<Conn, Requester<Conn>>();
  const ports: RemoteControlPorts<Conn> = {
    send: (to, message) => sent.push([to, message]),
    presenterOf: (slot) => (slot === SLOT ? "presenter" : undefined),
    slotPresentedBy: (conn) => (conn === "presenter" ? SLOT : null),
    requesterOf: (conn) => viewers.get(conn) ?? null,
    resolveName: async (userId) => `Nome de ${userId}`,
    now: () => clock,
    schedule: (fn) => timers.push(fn),
  };
  const relay = createRemoteControlRelay(ports);
  const addViewer = (conn: Conn, overrides: Partial<Requester<Conn>> = {}) =>
    viewers.set(conn, {
      conn, userId: `user-${conn}`, verified: true, watchingSlot: SLOT,
      spectatorOnly: false, hidden: false, isPresenterOfSlot: false, ...overrides,
    });
  const to = (conn: Conn) => sent.filter(([c]) => c === conn).map(([, m]) => m);
  const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
  return { relay, sent, to, addViewer, timers, flush, advance: (ms: number) => (clock += ms) };
}

const move = { t: "move", x: 0.5, y: 0.5 };

describe("remote control in the relay", () => {
  it("shows the live as taking requests in its stream info", () => {
    const room = new Room("r", 10);
    room.allocateSlot("presenter" as never, "p", null, undefined);
    room.setRemoteControl(SLOT, true);
    expect(room.streams[0]).toMatchObject({ slot: SLOT, remoteControl: true });
    room.setRemoteControl(SLOT, false);
    expect(room.streams[0]?.remoteControl).toBeUndefined();
  });

  it("asks the presenter with the requester's name, then forwards input once allowed", async () => {
    const h = harness();
    h.addViewer("a");
    h.relay.setAvailable(SLOT, true);
    h.relay.onRequest("a", SLOT);
    await h.flush();
    expect(h.to("presenter")).toContainEqual({ kind: "remote-control-requested", userId: "user-a", name: "Nome de user-a" });
    expect(h.to("a")).toContainEqual(expect.objectContaining({ kind: "remote-control-state", state: "pending" }));

    h.relay.onAnswer("presenter", "user-a", true);
    expect(h.to("a")).toContainEqual(expect.objectContaining({ kind: "remote-control-state", state: "active", slot: SLOT }));

    h.relay.onInput("a", move);
    expect(h.to("presenter")).toContainEqual({ kind: "remote-input", event: move });
  });

  it("drops input from a third party, invalid events, and answers from anyone but the presenter", () => {
    const h = harness();
    h.addViewer("a");
    h.addViewer("b");
    h.relay.setAvailable(SLOT, true);
    h.relay.onRequest("a", SLOT);
    h.relay.onAnswer("b", "user-a", true);
    h.relay.onInput("a", move);
    h.relay.onAnswer("presenter", "user-a", true);
    h.relay.onInput("b", move);
    h.relay.onInput("a", { t: "move", x: 2, y: 0 });
    expect(h.to("presenter").filter((m) => m.kind === "remote-input")).toEqual([]);
  });

  it("caps forwarded input at 240 a second per connection", () => {
    const h = harness();
    h.addViewer("a");
    h.relay.setAvailable(SLOT, true);
    h.relay.onRequest("a", SLOT);
    h.relay.onAnswer("presenter", "user-a", true);
    for (let i = 0; i < 300; i++) h.relay.onInput("a", move);
    expect(h.to("presenter").filter((m) => m.kind === "remote-input")).toHaveLength(240);
  });

  it("tells the presenter when the controller disconnects, and the viewer when the live stops", () => {
    const h = harness();
    h.addViewer("a");
    h.relay.setAvailable(SLOT, true);
    h.relay.onRequest("a", SLOT);
    h.relay.onAnswer("presenter", "user-a", true);
    h.relay.onConnGone("a");
    expect(h.to("presenter")).toContainEqual(expect.objectContaining({ state: "ended", reason: "left" }));

    h.addViewer("b");
    h.relay.onRequest("b", SLOT);
    h.relay.onSlotGone(SLOT);
    expect(h.to("b")).toContainEqual(expect.objectContaining({ state: "ended" }));
  });

  it("expires an unanswered request when its timer fires", () => {
    const h = harness();
    h.addViewer("a");
    h.relay.setAvailable(SLOT, true);
    h.relay.onRequest("a", SLOT);
    expect(h.timers).toHaveLength(1);
    h.advance(30_001);
    h.timers[0]!();
    expect(h.to("a")).toContainEqual(expect.objectContaining({ state: "ended", reason: "expired" }));
  });

  it("lets either side release", () => {
    const h = harness();
    h.addViewer("a");
    h.relay.setAvailable(SLOT, true);
    h.relay.onRequest("a", SLOT);
    h.relay.onAnswer("presenter", "user-a", true);
    h.relay.onRelease("presenter");
    expect(h.to("a")).toContainEqual(expect.objectContaining({ state: "ended", reason: "released" }));
    h.relay.onRequest("a", SLOT);
    h.relay.onRelease("a");
    expect(h.to("presenter").at(-1)).toMatchObject({ state: "ended", reason: "released" });
  });

  it("never asks the presenter about a request that is no longer the pending one", async () => {
    const h = harness();
    h.addViewer("a");
    h.addViewer("b");
    h.relay.setAvailable(SLOT, true);
    h.relay.onRequest("a", SLOT);
    h.relay.onRelease("a");
    h.relay.onRequest("b", SLOT);
    await h.flush();
    const asked = h.to("presenter").filter((m) => m.kind === "remote-control-requested");
    expect(asked).toEqual([{ kind: "remote-control-requested", userId: "user-b", name: "Nome de user-b" }]);
  });
});
