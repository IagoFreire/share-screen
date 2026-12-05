import { randomBytes } from "node:crypto";
import { Router } from "express";
import type { ActiveBroadcast, DesktopUser } from "@screenshare-bot/shared";
import { createSessionToken } from "../auth/session.js";
import type { PairCodes } from "../auth/pairCodes.js";
import type { ChampionRoles } from "../lol/championRoles.js";
import type { MatchPush } from "../push/matchPush.js";
import { requireSession } from "./desktopRoutes.js";

/**
 * Login and live list for the phone PWA. The phone has no loopback port to listen on, so
 * Discord redirects back to the relay itself. A cookie set when the login starts ties the
 * callback to the same browser: the session only reaches whoever began that login.
 */
export interface MobileRouterDeps {
  clientId: string;
  /** Must be registered in the Developer Portal (OAuth2 > Redirects). */
  redirectUri: string;
  exchangeCode(code: string): Promise<{ access_token: string }>;
  fetchUser(accessToken: string): Promise<DesktopUser>;
  listLives(userId: string): Promise<ActiveBroadcast[]>;
  /** Null when the source can't be reached: the phone then shows no lane filter. */
  championRoles(): Promise<ChampionRoles | null>;
  /** "Partida encontrada" notifications for phones whose app is closed. */
  push: Pick<MatchPush, "publicKey" | "subscribe" | "unsubscribe">;
  /** "Entrar com código do PC": codes the logged-in desktop app hands out. */
  pairCodes: Pick<PairCodes, "redeem">;
  now(): number;
  secret: string;
}

const STATE_COOKIE = "janja_oauth_state";
const COOKIE_PATH = "/api/mobile";
const STATE_TTL_MS = 10 * 60 * 1000;
const APP_PAGE = "/mobile";

function readCookie(header: string | undefined, name: string): string | null {
  const entry = (header ?? "").split(";").map((part) => part.trim().split("="));
  return entry.find(([key]) => key === name)?.[1] ?? null;
}

export function createMobileRouter(deps: MobileRouterDeps): Router {
  const router = Router();
  const secure = deps.redirectUri.startsWith("https:");

  router.get("/login", (_req, res) => {
    const state = randomBytes(24).toString("hex");
    res.cookie(STATE_COOKIE, state, {
      httpOnly: true,
      sameSite: "lax",
      secure,
      maxAge: STATE_TTL_MS,
      path: COOKIE_PATH,
    });
    const query = new URLSearchParams({
      client_id: deps.clientId,
      response_type: "code",
      scope: "identify",
      redirect_uri: deps.redirectUri,
      state,
    });
    res.redirect(`https://discord.com/oauth2/authorize?${query}`);
  });

  router.get("/callback", async (req, res) => {
    const { code, state } = req.query;
    const expected = readCookie(req.headers.cookie, STATE_COOKIE);
    res.clearCookie(STATE_COOKIE, { path: COOKIE_PATH });
    if (typeof code !== "string" || !code || !expected || state !== expected) {
      res.redirect(`${APP_PAGE}#error=login`);
      return;
    }

    try {
      const token = await deps.exchangeCode(code);
      const user = await deps.fetchUser(token.access_token);
      const login = { session: createSessionToken(user.id, deps.now(), deps.secret), user };
      // In the fragment, which browsers never send to a server or write to its logs.
      res.redirect(`${APP_PAGE}#login=${Buffer.from(JSON.stringify(login)).toString("base64url")}`);
    } catch (error) {
      console.error("Mobile login failed:", error);
      res.redirect(`${APP_PAGE}#error=login`);
    }
  });

  router.post("/pair", (req, res) => {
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
    res.json({ session: createSessionToken(result.user.id, deps.now(), deps.secret), user: result.user });
  });

  router.get("/lives", requireSession(deps), async (_req, res) => {
    try {
      res.json({ broadcasts: await deps.listLives(res.locals.userId as string) });
    } catch (error) {
      console.warn("Mobile live list failed:", error);
      res.status(503).json({ error: "lives-unavailable" });
    }
  });

  router.get("/push/key", async (_req, res) => {
    try {
      res.json({ publicKey: await deps.push.publicKey() });
    } catch (error) {
      console.error("Push key unavailable:", error);
      res.status(503).json({ error: "push-unavailable" });
    }
  });

  router.post("/push/subscribe", requireSession(deps), async (req, res) => {
    const ok = await deps.push.subscribe(res.locals.userId as string, (req.body as { subscription?: unknown })?.subscription);
    if (ok) res.status(204).end();
    else res.status(400).json({ error: "invalid-subscription" });
  });

  router.post("/push/unsubscribe", requireSession(deps), async (req, res) => {
    const endpoint = (req.body as { endpoint?: unknown })?.endpoint;
    if (typeof endpoint !== "string") {
      res.status(400).json({ error: "invalid-endpoint" });
      return;
    }
    await deps.push.unsubscribe(res.locals.userId as string, endpoint);
    res.status(204).end();
  });

  // Public game data, the same for everyone, so no session needed.
  router.get("/champion-roles", async (_req, res) => {
    const roles = await deps.championRoles();
    if (!roles) {
      res.status(503).json({ error: "roles-unavailable" });
      return;
    }
    res.set("Cache-Control", "public, max-age=3600").json({ roles });
  });

  return router;
}
