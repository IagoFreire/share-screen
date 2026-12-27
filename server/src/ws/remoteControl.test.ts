import { describe, expect, it } from "vitest";
import { createRateLimiter, createRemoteControl, markControl, type Requester } from "./remoteControl.js";

type Conn = string;
const PRESENTER: Conn = "presenter";
const SLOT = 1;

function setup() {
  const rc = createRemoteControl<Conn>();
  rc.setAvailable(SLOT, true);
  return rc;
}

function viewer(conn: Conn, overrides: Partial<Requester<Conn>> = {}): Requester<Conn> {
  return {
    conn,
    userId: `user-${conn}`,
    verified: true,
    watchingSlot: SLOT,
    spectatorOnly: false,
    hidden: false,
    isPresenterOfSlot: false,
    ...overrides,
  };
}

const room = [viewer("a"), viewer("b"), viewer("c")];

describe("remote control state", () => {
  it("hands control at once and forwards only from the chosen connection", () => {
    const rc = setup();
    const active = rc.grant(SLOT, PRESENTER, "user-a", room);
    expect(active.map((c) => [c.to, c.state, c.toPresenter])).toEqual([
      [PRESENTER, "active", true],
      ["a", "active", false],
    ]);
    expect(rc.canForward(SLOT, "a")).toBe(true);
    expect(rc.canForward(SLOT, "a-second-tab")).toBe(false);
    expect(rc.canForward(SLOT, "b")).toBe(false);
    expect(rc.holderOf(SLOT)).toBe("user-a");
  });

  it("moves control to someone else, ending it for the one who had it", () => {
    const rc = setup();
    rc.grant(SLOT, PRESENTER, "user-a", room);
    const moved = rc.grant(SLOT, PRESENTER, "user-b", room);
    expect(moved.map((c) => [c.to, c.state, c.reason])).toEqual([
      [PRESENTER, "ended", "released"],
      ["a", "ended", "released"],
      [PRESENTER, "active", undefined],
      ["b", "active", undefined],
    ]);
    expect(rc.canForward(SLOT, "a")).toBe(false);
    expect(rc.canForward(SLOT, "b")).toBe(true);
  });

  it("does nothing when granting the one already in control", () => {
    const rc = setup();
    rc.grant(SLOT, PRESENTER, "user-a", room);
    expect(rc.grant(SLOT, PRESENTER, "user-a", room)).toEqual([]);
  });

  it.each([
    ["unverified", { verified: false }],
    ["spectator only", { spectatorOnly: true }],
    ["hidden admin", { hidden: true }],
    ["watching another live", { watchingSlot: 2 }],
    ["the presenter themself", { isPresenterOfSlot: true }],
  ])("tells the presenter it can't hand control to someone %s", (_label, overrides) => {
    const rc = setup();
    expect(rc.grant(SLOT, PRESENTER, "user-a", [viewer("a", overrides)])).toEqual([
      expect.objectContaining({ to: PRESENTER, state: "ended", reason: "unavailable", toPresenter: true }),
    ]);
    expect(rc.canForward(SLOT, "a")).toBe(false);
  });

  it("refuses a grant for someone not in the room or a live that doesn't take it", () => {
    const rc = setup();
    expect(rc.grant(SLOT, PRESENTER, "user-z", room)).toEqual([expect.objectContaining({ reason: "unavailable" })]);
    rc.setAvailable(SLOT, false);
    expect(rc.grant(SLOT, PRESENTER, "user-a", room)).toEqual([expect.objectContaining({ reason: "unavailable" })]);
  });

  it("picks the eligible connection when the same user has several", () => {
    const rc = setup();
    const tabs = [viewer("a-web", { userId: "user-a", verified: false }), viewer("a-app", { userId: "user-a" })];
    rc.grant(SLOT, PRESENTER, "user-a", tabs);
    expect(rc.canForward(SLOT, "a-app")).toBe(true);
    expect(rc.canForward(SLOT, "a-web")).toBe(false);
  });

  it("ends when the controller leaves, lets go, the live goes away or the presenter takes it back", () => {
    const rc = setup();
    rc.grant(SLOT, PRESENTER, "user-a", room);
    expect(rc.connGone("a").map((c) => [c.to, c.reason])).toEqual([
      [PRESENTER, "left"],
      ["a", "left"],
    ]);

    rc.grant(SLOT, PRESENTER, "user-b", room);
    expect(rc.releaseByPresenter(SLOT).map((c) => c.reason)).toEqual(["released", "released"]);

    rc.grant(SLOT, PRESENTER, "user-c", room);
    expect(rc.releaseByConn("c").map((c) => c.reason)).toEqual(["released", "released"]);
    expect(rc.releaseByConn("c")).toEqual([]);

    rc.grant(SLOT, PRESENTER, "user-a", room);
    expect(rc.slotGone(SLOT).map((c) => [c.to, c.state])).toEqual([
      [PRESENTER, "ended"],
      ["a", "ended"],
    ]);
    expect(rc.grant(SLOT, PRESENTER, "user-b", room)).toEqual([expect.objectContaining({ reason: "unavailable" })]);
  });
});

describe("admin takes control", () => {
  it("starts control at once, telling the presenter it was an admin takeover", () => {
    const rc = setup();
    const active = rc.take(SLOT, PRESENTER, "a", "user-a", room);
    expect(active.map((c) => [c.to, c.state, c.toPresenter, c.admin])).toEqual([
      [PRESENTER, "active", true, true],
      ["a", "active", false, undefined],
    ]);
    expect(rc.canForward(SLOT, "a")).toBe(true);
    expect(rc.holderOf(SLOT)).toBe("user-a");
  });

  it("takes control from whoever had it", () => {
    const rc = setup();
    rc.grant(SLOT, PRESENTER, "user-a", room);
    const moved = rc.take(SLOT, PRESENTER, "b", "user-b", room);
    expect(moved.map((c) => [c.to, c.state, c.reason])).toEqual([
      [PRESENTER, "ended", "released"],
      ["a", "ended", "released"],
      [PRESENTER, "active", undefined],
      ["b", "active", undefined],
    ]);
    expect(rc.canForward(SLOT, "b")).toBe(true);
  });

  it("does nothing when the live isn't offering control", () => {
    const rc = createRemoteControl<Conn>();
    expect(rc.take(SLOT, PRESENTER, "a", "user-a", room)).toEqual([]);
  });

  it("does nothing when the taker isn't watching that live", () => {
    const rc = setup();
    const away = [viewer("a", { watchingSlot: 7 })];
    expect(rc.take(SLOT, PRESENTER, "a", "user-a", away)).toEqual([]);
  });

  it("lets a hidden admin take control", () => {
    const rc = setup();
    const hidden = [viewer("a", { hidden: true })];
    const active = rc.take(SLOT, PRESENTER, "a", "user-a", hidden);
    expect(active.map((c) => [c.to, c.state])).toEqual([
      [PRESENTER, "active"],
      ["a", "active"],
    ]);
  });

  it("does nothing when the taker already holds control", () => {
    const rc = setup();
    rc.take(SLOT, PRESENTER, "a", "user-a", room);
    expect(rc.take(SLOT, PRESENTER, "a", "user-a", room)).toEqual([]);
  });
});

describe("viewer list marks", () => {
  it("marks who can be handed control of the live they watch, and who has it", () => {
    const rc = setup();
    rc.grant(SLOT, PRESENTER, "user-a", room);
    const people = [
      { userId: "user-a", slot: SLOT },
      { userId: "user-b", slot: SLOT },
      { userId: "user-web", slot: SLOT },
      { userId: "user-c", slot: 3 },
      { userId: null, slot: SLOT },
    ];
    const viewers = [...room, viewer("web", { verified: false })];
    expect(markControl(people, viewers, rc)).toEqual([
      { userId: "user-a", slot: SLOT, canControl: true, inControl: true },
      { userId: "user-b", slot: SLOT, canControl: true },
      { userId: "user-web", slot: SLOT },
      { userId: "user-c", slot: 3 },
      { userId: null, slot: SLOT },
    ]);
  });
});

describe("rate limiter", () => {
  it("allows 240 events a second", () => {
    let clock = 0;
    const limiter = createRateLimiter(240, () => clock);
    for (let i = 0; i < 240; i++) expect(limiter.allow()).toBe(true);
    expect(limiter.allow()).toBe(false);
    clock += 1000;
    expect(limiter.allow()).toBe(true);
  });
});
