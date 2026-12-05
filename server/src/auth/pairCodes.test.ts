import { describe, expect, test } from "vitest";
import type { DesktopUser } from "@screenshare-bot/shared";
import { createPairCodes, MAX_FAILURES_PER_MINUTE, PAIR_CODE_TTL_MS } from "./pairCodes";

const USER: DesktopUser = { id: "42", username: "iago", globalName: "Iago", avatarUrl: null };

function setup(codes: string[] = ["111111", "222222", "333333"]) {
  let now = 1_000_000;
  let next = 0;
  const pairCodes = createPairCodes({ now: () => now, randomCode: () => codes[next++ % codes.length] });
  return { pairCodes, advance: (ms: number) => (now += ms) };
}

describe("pair codes", () => {
  test("a code logs in once, as the account that asked for it", () => {
    const { pairCodes } = setup();
    const { code } = pairCodes.issue(USER);

    expect(code).toMatch(/^\d{6}$/);
    expect(pairCodes.redeem(code)).toEqual({ ok: true, user: USER });
    expect(pairCodes.redeem(code)).toEqual({ ok: false, reason: "invalid" });
  });

  test("accepts the code typed with spaces", () => {
    const { pairCodes } = setup();
    pairCodes.issue(USER);

    expect(pairCodes.redeem("111 111")).toEqual({ ok: true, user: USER });
  });

  test("stops working after a few minutes", () => {
    const { pairCodes, advance } = setup();
    const { code } = pairCodes.issue(USER);

    advance(PAIR_CODE_TTL_MS);

    expect(pairCodes.redeem(code)).toEqual({ ok: false, reason: "invalid" });
  });

  test("a new code replaces the account's older one", () => {
    const { pairCodes } = setup();
    const first = pairCodes.issue(USER).code;
    const second = pairCodes.issue(USER).code;

    expect(pairCodes.redeem(first)).toEqual({ ok: false, reason: "invalid" });
    expect(pairCodes.redeem(second)).toEqual({ ok: true, user: USER });
  });

  test("never hands out a code that is already in use", () => {
    const { pairCodes } = setup(["111111", "111111", "222222"]);
    const other: DesktopUser = { ...USER, id: "43" };

    const a = pairCodes.issue(USER).code;
    const b = pairCodes.issue(other).code;

    expect(a).not.toBe(b);
  });

  test("blocks every try for a minute after too many wrong codes", () => {
    const { pairCodes, advance } = setup();
    const { code } = pairCodes.issue(USER);

    for (let i = 0; i < MAX_FAILURES_PER_MINUTE; i++) pairCodes.redeem("999999");
    expect(pairCodes.redeem(code)).toEqual({ ok: false, reason: "too-many" });

    advance(60_000);
    expect(pairCodes.redeem(code)).toEqual({ ok: true, user: USER });
  });
});
