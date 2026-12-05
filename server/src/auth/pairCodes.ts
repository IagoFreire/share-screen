import { randomInt } from "node:crypto";
import type { DesktopUser } from "@screenshare-bot/shared";

/**
 * "Entrar com código do PC": the logged-in desktop app asks for a 6-digit code and the
 * phone types it in, getting a session for the same Discord account without going
 * through Discord again. A code works once, for a few minutes; wrong guesses are capped
 * relay-wide so a million combinations can't be tried.
 */

export const PAIR_CODE_TTL_MS = 5 * 60 * 1000;
export const PAIR_CODE_LENGTH = 6;
/** Wrong codes allowed per minute, from everyone together; then every try fails for the rest of it. */
export const MAX_FAILURES_PER_MINUTE = 30;
const MINUTE_MS = 60 * 1000;

export type RedeemResult = { ok: true; user: DesktopUser } | { ok: false; reason: "invalid" | "too-many" };

export interface PairCodes {
  /** A new code for this account; any older one of the same account stops working. */
  issue(user: DesktopUser): { code: string; expiresAt: number };
  redeem(code: string): RedeemResult;
}

export interface PairCodesDeps {
  now(): number;
  randomCode?(): string;
}

const CODE_PATTERN = new RegExp(`^\\d{${PAIR_CODE_LENGTH}}$`);

export function createPairCodes(deps: PairCodesDeps): PairCodes {
  const randomCode = deps.randomCode ?? (() => String(randomInt(0, 10 ** PAIR_CODE_LENGTH)).padStart(PAIR_CODE_LENGTH, "0"));
  const codes = new Map<string, { user: DesktopUser; expiresAt: number }>();
  let failures = { windowStart: 0, count: 0 };

  function dropExpired(now: number): void {
    for (const [code, entry] of codes) if (entry.expiresAt <= now) codes.delete(code);
  }

  function countFailure(now: number): boolean {
    if (now - failures.windowStart >= MINUTE_MS) failures = { windowStart: now, count: 0 };
    failures = { ...failures, count: failures.count + 1 };
    return failures.count > MAX_FAILURES_PER_MINUTE;
  }

  return {
    issue(user) {
      const now = deps.now();
      dropExpired(now);
      for (const [code, entry] of codes) if (entry.user.id === user.id) codes.delete(code);
      let code = randomCode();
      while (codes.has(code)) code = randomCode();
      const expiresAt = now + PAIR_CODE_TTL_MS;
      codes.set(code, { user, expiresAt });
      return { code, expiresAt };
    },

    redeem(raw) {
      const now = deps.now();
      const blocked = now - failures.windowStart < MINUTE_MS && failures.count >= MAX_FAILURES_PER_MINUTE;
      if (blocked) return { ok: false, reason: "too-many" };
      dropExpired(now);
      const code = raw.replace(/\s/g, "");
      const entry = CODE_PATTERN.test(code) ? codes.get(code) : undefined;
      if (!entry) return { ok: false, reason: countFailure(now) ? "too-many" : "invalid" };
      codes.delete(code);
      return { ok: true, user: entry.user };
    },
  };
}
