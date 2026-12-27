import { describe, expect, it } from "vitest";
import type { ControlMessage } from "@screenshare-bot/shared";
import type { Requester } from "./remoteControl.js";
import { createRemoteControlRelay, type RemoteControlPorts } from "./remoteControlRelay.js";
import { Room } from "./room.js";

type Conn = string;
const SLOT = 0;

function harness() {
  const sent: Array<[Conn, ControlMessage]> = [];
  const viewers = new Map<Conn, Requester<Conn>>();
  const ports: RemoteControlPorts<Conn> = {
    send: (to, message) => sent.push([to, message]),
    presenterOf: (slot) => (slot === SLOT ? "presenter" : undefined),
    slotPresentedBy: (conn) => (conn === "presenter" ? SLOT : null),
    requesterOf: (conn) => viewers.get(conn) ?? null,
    viewers: () => [...viewers.values()],
    now: () => 0,
  };
  const relay = createRemoteControlRelay(ports);
  const addViewer = (conn: Conn, overrides: Partial<Requester<Conn>> = {}) =>
    viewers.set(conn, {
      conn, userId: `user-${conn}`, verified: true, watchingSlot: SLOT,
      spectatorOnly: false, hidden: false, isPresenterOfSlot: false, ...overrides,
    });
  const to = (conn: Conn) => sent.filter(([c]) => c === conn).map(([, m]) => m);
  return { relay, sent, to, addViewer };
}

const move = { t: "move", x: 0.5, y: 0.5 };

describe("remote control in the relay", () => {
  it("shows the live as able to hand control in its stream info", () => {
    const room = new Room("r", 10);
    room.allocateSlot("presenter" as never, "p", null, undefined);
    room.setRemoteControl(SLOT, true);
    expect(room.streams[0]).toMatchObject({ slot: SLOT, remoteControl: true });
    room.setRemoteControl(SLOT, false);
    expect(room.streams[0]?.remoteControl).toBeUndefined();
  });

  it("hands control when the presenter picks a viewer, then forwards their input", () => {
    const h = harness();
    h.addViewer("a");
    h.relay.setAvailable(SLOT, true);
    h.relay.onGrant("presenter", "user-a");
    expect(h.to("a")).toEqual([{ kind: "remote-control-state", slot: SLOT, state: "active", userId: "user-a" }]);
    expect(h.to("presenter")).toEqual([{ kind: "remote-control-state", slot: SLOT, state: "active", userId: "user-a" }]);

    h.relay.onInput("a", move);
    expect(h.to("presenter")).toContainEqual({ kind: "remote-input", event: move });
  });

  it("lets an admin viewer take control themselves, telling the presenter it was a takeover", () => {
    const h = harness();
    h.addViewer("a");
    h.relay.setAvailable(SLOT, true);
    h.relay.onTake("a");
    expect(h.to("presenter")).toEqual([
      { kind: "remote-control-state", slot: SLOT, state: "active", userId: "user-a", admin: true },
    ]);
    expect(h.to("a")).toEqual([{ kind: "remote-control-state", slot: SLOT, state: "active", userId: "user-a" }]);
    h.relay.onInput("a", move);
    expect(h.to("presenter")).toContainEqual({ kind: "remote-input", event: move });
  });

  it("ignores a take from someone the relay doesn't know as a viewer", () => {
    const h = harness();
    h.relay.setAvailable(SLOT, true);
    h.relay.onTake("ghost");
    expect(h.sent).toEqual([]);
  });

  it("ignores a grant from anyone but the presenter, and input from anyone but the chosen viewer", () => {
    const h = harness();
    h.addViewer("a");
    h.addViewer("b");
    h.relay.setAvailable(SLOT, true);
    h.relay.onGrant("b", "user-b");
    h.relay.onInput("b", move);
    expect(h.sent).toEqual([]);

    h.relay.onGrant("presenter", "user-a");
    h.relay.onInput("b", move);
    h.relay.onInput("a", { t: "move", x: 2, y: 0 });
    expect(h.to("presenter").filter((m) => m.kind === "remote-input")).toEqual([]);
  });

  it("caps forwarded input at 240 a second per connection", () => {
    const h = harness();
    h.addViewer("a");
    h.relay.setAvailable(SLOT, true);
    h.relay.onGrant("presenter", "user-a");
    for (let i = 0; i < 300; i++) h.relay.onInput("a", move);
    expect(h.to("presenter").filter((m) => m.kind === "remote-input")).toHaveLength(240);
  });

  it("tells the presenter when the controller disconnects, and the viewer when the live stops", () => {
    const h = harness();
    h.addViewer("a");
    h.addViewer("b");
    h.relay.setAvailable(SLOT, true);
    h.relay.onGrant("presenter", "user-a");
    h.relay.onConnGone("a");
    expect(h.to("presenter")).toContainEqual(expect.objectContaining({ state: "ended", reason: "left" }));

    h.relay.onGrant("presenter", "user-b");
    h.relay.onSlotGone(SLOT);
    expect(h.to("b").at(-1)).toMatchObject({ state: "ended", reason: "left" });
  });

  it("lets either side release", () => {
    const h = harness();
    h.addViewer("a");
    h.relay.setAvailable(SLOT, true);
    h.relay.onGrant("presenter", "user-a");
    h.relay.onRelease("presenter");
    expect(h.to("a").at(-1)).toMatchObject({ state: "ended", reason: "released" });
    h.relay.onGrant("presenter", "user-a");
    h.relay.onRelease("a");
    expect(h.to("presenter").at(-1)).toMatchObject({ state: "ended", reason: "released" });
  });

  it("marks the viewer list for the presenter", () => {
    const h = harness();
    h.addViewer("a");
    h.relay.setAvailable(SLOT, true);
    h.relay.onGrant("presenter", "user-a");
    expect(h.relay.markPeople([{ userId: "user-a", slot: SLOT, name: "A" }])).toEqual([
      { userId: "user-a", slot: SLOT, name: "A", canControl: true, inControl: true },
    ]);
  });
});
