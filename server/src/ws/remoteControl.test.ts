import { describe, expect, it } from "vitest";
import { createRateLimiter, createRemoteControl, type Requester } from "./remoteControl.js";

type Conn = string;
const PRESENTER: Conn = "presenter";
const SLOT = 1;

function setup() {
  let clock = 0;
  const rc = createRemoteControl<Conn>({ now: () => clock });
  rc.setAvailable(SLOT, true);
  return { rc, advance: (ms: number) => (clock += ms) };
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

describe("remote control state", () => {
  it("forwards only from the connection that was allowed", () => {
    const { rc } = setup();
    const pending = rc.request(SLOT, viewer("a"), PRESENTER);
    expect(pending.map((c) => [c.to, c.state])).toEqual([
      [PRESENTER, "pending"],
      ["a", "pending"],
    ]);
    expect(rc.canForward(SLOT, "a")).toBe(false);

    const active = rc.answer(SLOT, "user-a", true);
    expect(active.map((c) => [c.to, c.state, c.toPresenter])).toEqual([
      [PRESENTER, "active", true],
      ["a", "active", false],
    ]);
    expect(rc.canForward(SLOT, "a")).toBe(true);
    expect(rc.canForward(SLOT, "a-second-tab")).toBe(false);
    expect(rc.canForward(SLOT, "b")).toBe(false);
  });

  it("tells both sides when the presenter refuses", () => {
    const { rc } = setup();
    rc.request(SLOT, viewer("a"), PRESENTER);
    const ended = rc.answer(SLOT, "user-a", false);
    expect(ended.map((c) => [c.to, c.state, c.reason])).toEqual([
      [PRESENTER, "ended", "denied"],
      ["a", "ended", "denied"],
    ]);
    expect(rc.canForward(SLOT, "a")).toBe(false);
  });

  it("answers busy, to the asker only, while someone else is pending or in control", () => {
    const { rc } = setup();
    rc.request(SLOT, viewer("a"), PRESENTER);
    expect(rc.request(SLOT, viewer("b"), PRESENTER)).toEqual([
      expect.objectContaining({ to: "b", state: "ended", reason: "busy", toPresenter: false }),
    ]);
    rc.answer(SLOT, "user-a", true);
    expect(rc.request(SLOT, viewer("b"), PRESENTER)).toEqual([
      expect.objectContaining({ to: "b", reason: "busy" }),
    ]);
  });

  it.each([
    ["unverified", { verified: false }],
    ["spectator only", { spectatorOnly: true }],
    ["hidden admin", { hidden: true }],
    ["watching another live", { watchingSlot: 2 }],
    ["the presenter themself", { isPresenterOfSlot: true }],
  ])("refuses a request from someone %s", (_label, overrides) => {
    const { rc } = setup();
    expect(rc.request(SLOT, viewer("a", overrides), PRESENTER)).toEqual([
      expect.objectContaining({ to: "a", state: "ended", reason: "unavailable" }),
    ]);
  });

  it("refuses a request for a live that doesn't take them", () => {
    const { rc } = setup();
    rc.setAvailable(SLOT, false);
    expect(rc.request(SLOT, viewer("a"), PRESENTER)).toEqual([
      expect.objectContaining({ reason: "unavailable" }),
    ]);
  });

  it("expires an unanswered request after 30 s", () => {
    const { rc, advance } = setup();
    rc.request(SLOT, viewer("a"), PRESENTER);
    expect(rc.hasPending()).toBe(true);
    advance(29_999);
    expect(rc.expire()).toEqual([]);
    advance(2);
    expect(rc.expire().map((c) => [c.to, c.reason])).toEqual([
      [PRESENTER, "expired"],
      ["a", "expired"],
    ]);
    expect(rc.hasPending()).toBe(false);
  });

  it("ignores an answer for someone who isn't pending", () => {
    const { rc } = setup();
    rc.request(SLOT, viewer("a"), PRESENTER);
    expect(rc.answer(SLOT, "user-b", true)).toEqual([]);
    expect(rc.canForward(SLOT, "a")).toBe(false);
  });

  it("ends when the controller leaves, the live goes away or the presenter takes it back", () => {
    const { rc } = setup();
    rc.request(SLOT, viewer("a"), PRESENTER);
    rc.answer(SLOT, "user-a", true);
    expect(rc.connGone("a").map((c) => [c.to, c.reason])).toEqual([
      [PRESENTER, "left"],
      ["a", "left"],
    ]);

    rc.request(SLOT, viewer("b"), PRESENTER);
    rc.answer(SLOT, "user-b", true);
    expect(rc.releaseByPresenter(SLOT).map((c) => c.reason)).toEqual(["released", "released"]);

    rc.request(SLOT, viewer("c"), PRESENTER);
    expect(rc.slotGone(SLOT).map((c) => [c.to, c.state])).toEqual([
      [PRESENTER, "ended"],
      ["c", "ended"],
    ]);
    expect(rc.request(SLOT, viewer("d"), PRESENTER)).toEqual([
      expect.objectContaining({ reason: "unavailable" }),
    ]);
  });

  it("lets the viewer cancel their own request and allows a new one after", () => {
    const { rc } = setup();
    rc.request(SLOT, viewer("a"), PRESENTER);
    expect(rc.releaseByConn("a").map((c) => c.reason)).toEqual(["released", "released"]);
    expect(rc.releaseByConn("a")).toEqual([]);
    expect(rc.request(SLOT, viewer("b"), PRESENTER).map((c) => c.state)).toEqual(["pending", "pending"]);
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
