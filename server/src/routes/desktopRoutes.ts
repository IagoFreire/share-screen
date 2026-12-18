import { Router, type NextFunction, type Request, type Response } from "express";
import type { DesktopLoginResponse, DesktopUser, VoiceLocation } from "@screenshare-bot/shared";
import type { PairCodes } from "../auth/pairCodes.js";
import { createSessionToken, verifySessionToken } from "../auth/session.js";

/**
 * HTTP API for the desktop app. Everything Discord-facing is injected so the routes can
 * be exercised without a network: app.ts wires in the real OAuth exchange and clock.
 */
export interface DesktopRouterDeps {
  /** Swaps an OAuth code (from the app's loopback redirect) for a Discord access token. */
  exchangeCode(code: string): Promise<{ access_token: string }>;
  fetchUser(accessToken: string): Promise<DesktopUser>;
  /** Rejects (VoiceLookupError) when Discord couldn't answer, resolves null when not in voice. */
  locateVoice(userId: string, options?: { fresh?: boolean }): Promise<VoiceLocation | null>;
  /** "Conectar celular" hands codes out; "Entrar com código" takes one from the phone's sibling, the Activity or another PC. */
  pairCodes: Pick<PairCodes, "issue" | "redeem">;
  now(): number;
  secret: string;
}

const BEARER_PREFIX = "Bearer ";

/** Rejects requests without a valid desktop session; sets res.locals.userId otherwise. */
export function requireSession(deps: Pick<DesktopRouterDeps, "now" | "secret">) {
  return (req: Request, res: Response, next: NextFunction): void => {
    const header = req.header("authorization") ?? "";
    const token = header.startsWith(BEARER_PREFIX) ? header.slice(BEARER_PREFIX.length) : "";
    const userId = token ? verifySessionToken(token, deps.now(), deps.secret) : null;
    if (!userId) {
      res.status(401).json({ error: "invalid-session" });
      return;
    }
    res.locals.userId = userId;
    next();
  };
}

export function createDesktopRouter(deps: DesktopRouterDeps): Router {
  const router = Router();
  const sessionGuard = requireSession(deps);

  router.post("/login", async (req, res) => {
    const { code } = (req.body ?? {}) as { code?: unknown };
    if (typeof code !== "string" || !code) {
      res.status(400).json({ error: "Missing `code`." });
      return;
    }

    try {
      const token = await deps.exchangeCode(code);
      const user = await deps.fetchUser(token.access_token);
      const body: DesktopLoginResponse = { session: createSessionToken(user.id, deps.now(), deps.secret), user };
      res.json(body);
    } catch (error) {
      console.error("Desktop login failed:", error);
      res.status(502).json({ error: "Discord login failed." });
    }
  });

  // Lets the app check a stored session at startup without touching Discord at all.
  router.get("/me", sessionGuard, (_req, res) => {
    res.json({ userId: res.locals.userId as string });
  });

  // "Entrar com código": a code made by a logged-in Janja or the Activity, instead of Discord.
  router.post("/pair-login", (req, res) => {
    const { code } = (req.body ?? {}) as { code?: unknown };
    if (typeof code !== "string" || code.length > 20) {
      res.status(400).json({ error: "bad-code" });
      return;
    }
    const result = deps.pairCodes.redeem(code);
    if (!result.ok) {
      res.status(result.reason === "too-many" ? 429 : 401).json({ error: result.reason });
      return;
    }
    const body: DesktopLoginResponse = { session: createSessionToken(result.user.id, deps.now(), deps.secret), user: result.user };
    res.json(body);
  });

  // The session proves who asks; the rest is only how the phone shows the account. An
  // avatar must be Discord's own picture, as the login gave it.
  router.post("/pair-code", sessionGuard, (req, res) => {
    const { user } = (req.body ?? {}) as { user?: Partial<DesktopUser> };
    const text = (value: unknown, max: number) => (typeof value === "string" && value.length <= max ? value : null);
    const avatarUrl = text(user?.avatarUrl, 512);
    const profile: DesktopUser = {
      id: res.locals.userId as string,
      username: text(user?.username, 64) ?? "Você",
      globalName: text(user?.globalName, 64),
      avatarUrl: avatarUrl?.startsWith("https://cdn.discordapp.com/") ? avatarUrl : null,
    };
    res.json(deps.pairCodes.issue(profile));
  });

  // A failed lookup is a 503, never `location: null`: the app keeps showing the last
  // known channel through a Discord hiccup instead of flashing "not in a voice channel".
  // `?fresh=1` (the app's window came back into focus) skips the short result cache.
  router.get("/voice", sessionGuard, async (req, res) => {
    try {
      const fresh = req.query.fresh === "1";
      res.json({ location: await deps.locateVoice(res.locals.userId as string, { fresh }) });
    } catch (error) {
      console.warn("Desktop voice lookup failed:", error);
      res.status(503).json({ error: "voice-lookup-failed" });
    }
  });

  return router;
}
