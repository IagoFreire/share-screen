import express, { type Express } from "express";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { config, assertDiscordOAuthConfigured, assertSessionConfigured } from "./config.js";
import { exchangeCodeForToken, fetchDiscordUser } from "./auth/discordOAuth.js";
import { createDesktopRouter } from "./routes/desktopRoutes.js";
import { createVoiceLocator, VoiceLookupError } from "./auth/voiceLocator.js";
import { resolveChannelName } from "./auth/discordNames.js";
import { createMobileRouter } from "./routes/mobileRoutes.js";
import { listLivesForMember } from "./ws/relay.js";
import { championRoles } from "./lol/championRoles.js";
import { matchPush } from "./push/matchPush.js";
import { createPairCodes } from "./auth/pairCodes.js";

const DISCORD_API_BASE = "https://discord.com/api/v10";
const HTTP_TOO_MANY_REQUESTS = 429;

const __dirname = path.dirname(fileURLToPath(import.meta.url));
// Built client bundle (client/dist), served as static files so the relay is a single process/port.
const clientDistPath = path.resolve(__dirname, "../../client/dist");
/** Shared by both APIs: the desktop hands codes out, the phone redeems them. */
const pairCodes = createPairCodes({ now: Date.now });
const NO_STORE = { "Cache-Control": "no-store, max-age=0", "CDN-Cache-Control": "no-store" };

/**
 * The desktop app's API, or -- when SESSION_SECRET is missing -- a stub that says so.
 * A misconfigured desktop login must never take the Activity down with it, so this
 * degrades to 503 instead of throwing at startup.
 */
function createDesktopApi(): express.RequestHandler {
  try {
    assertSessionConfigured();
  } catch (error) {
    console.warn(`Desktop app login disabled: ${(error as Error).message}`);
    return (_req, res) => {
      res.status(503).json({ error: "desktop-login-not-configured" });
    };
  }

  const voiceLocator = createVoiceLocator({
    fetchJson: fetchWithBotToken,
    now: Date.now,
    resolveChannelName,
  });

  return createDesktopRouter({
    exchangeCode: (code) => exchangeCodeForToken(code, config.desktopRedirectUri),
    fetchUser: fetchDiscordUser,
    locateVoice: (userId, options) => voiceLocator.locate(userId, options),
    pairCodes,
    now: Date.now,
    secret: config.sessionSecret,
  });
}

/** The phone PWA's API; needs the same session secret as the desktop app. */
function createMobileApi(): express.RequestHandler {
  try {
    assertSessionConfigured();
    assertDiscordOAuthConfigured();
  } catch (error) {
    console.warn(`Mobile login disabled: ${(error as Error).message}`);
    return (_req, res) => {
      res.status(503).json({ error: "mobile-login-not-configured" });
    };
  }

  return createMobileRouter({
    clientId: config.discordClientId,
    redirectUri: config.mobileRedirectUri,
    exchangeCode: (code) => exchangeCodeForToken(code, config.mobileRedirectUri),
    fetchUser: fetchDiscordUser,
    listLives: listLivesForMember,
    championRoles,
    push: matchPush,
    pairCodes,
    now: Date.now,
    secret: config.sessionSecret,
  });
}

/** Bot-token GET for the voice locator; without a token there is nothing to ask Discord with. */
async function fetchWithBotToken(apiPath: string): Promise<{ status: number; body: unknown }> {
  if (!config.discordBotToken) {
    throw new VoiceLookupError("DISCORD_BOT_TOKEN is not configured; the desktop app can't find voice channels.");
  }
  const response = await fetch(`${DISCORD_API_BASE}${apiPath}`, {
    headers: { Authorization: `Bot ${config.discordBotToken}` },
  });
  // A 429's body says how long to wait (retry_after); the locator may wait it out.
  const hasBody = response.ok || response.status === HTTP_TOO_MANY_REQUESTS;
  const body: unknown = hasBody ? await response.json().catch(() => null) : null;
  return { status: response.status, body };
}

export function createApp(): Express {
  const app = express();
  app.use(express.json());

  app.get("/api/health", (_req, res) => {
    res.json({ status: "ok" });
  });

  // Public, non-secret config the client needs before it can bootstrap the Discord SDK.
  // Serving it at runtime (instead of baking VITE_DISCORD_CLIENT_ID into the build)
  // means rotating the app's client ID is a server restart, not a client rebuild --
  // the two were previously duplicated in .env, and forgetting to rebuild after
  // rotating one left the Activity opening fine and failing silently at login.
  app.get("/api/config", (_req, res) => {
    res.json({ clientId: config.discordClientId });
  });

  // Called by the Activity client after discordSdk.commands.authorize() returns a `code`.
  app.post("/api/token", async (req, res) => {
    try {
      assertDiscordOAuthConfigured();
    } catch (error) {
      console.error(error);
      res.status(500).json({ error: "Server OAuth2 configuration is incomplete." });
      return;
    }

    const { code } = (req.body ?? {}) as { code?: unknown };
    if (typeof code !== "string" || !code) {
      res.status(400).json({ error: "Missing `code`." });
      return;
    }

    try {
      const token = await exchangeCodeForToken(code);
      res.json({ access_token: token.access_token });
    } catch (error) {
      console.error("OAuth2 token exchange failed:", error);
      res.status(502).json({ error: "Discord OAuth2 exchange failed." });
    }
  });

  // "Código de login" in the Activity: Discord itself says whose token this is, so the
  // code logs the phone or desktop app into that same account.
  app.post("/api/activity/pair-code", async (req, res) => {
    const header = req.header("authorization") ?? "";
    const token = header.startsWith("Bearer ") ? header.slice("Bearer ".length) : "";
    if (!token || token.length > 200) {
      res.status(401).json({ error: "missing-token" });
      return;
    }
    try {
      res.json(pairCodes.issue(await fetchDiscordUser(token)));
    } catch (error) {
      console.warn("Activity login code refused:", (error as Error).message);
      res.status(401).json({ error: "invalid-token" });
    }
  });

  app.use("/api/desktop", createDesktopApi());
  app.use("/api/mobile", createMobileApi());

  // `extensions` lets each page open without ".html" (/mobile for mobile.html).
  // Pages and the files that say which build is current are never kept by the browser
  // or a CDN, so a new build reaches everyone at once; the bundles they point to have
  // the content hash in their name and can be kept forever.
  app.use(
    express.static(clientDistPath, {
      extensions: ["html"],
      setHeaders: (res, filePath) => {
        if (/[\\/]assets[\\/]/.test(filePath)) res.set("Cache-Control", "public, max-age=31536000, immutable");
        else res.set(NO_STORE);
      },
    }),
  );
  app.get("*", (_req, res) => {
    res.set(NO_STORE).sendFile(path.join(clientDistPath, "index.html"));
  });

  return app;
}
