import type { AddressInfo } from "node:net";
import type { Server } from "node:http";
import express from "express";
import { afterEach, describe, expect, it } from "vitest";
import type { DesktopUser, VoiceLocation } from "@screenshare-bot/shared";
import { createPairCodes } from "../auth/pairCodes.js";
import { createSessionToken, verifySessionToken } from "../auth/session.js";
import { VoiceLookupError } from "../auth/voiceLocator.js";
import { createDesktopRouter, type DesktopRouterDeps } from "./desktopRoutes.js";

const SECRET = "test-secret-that-is-at-least-32-characters-long";
const NOW = 1_800_000_000_000;
const USER: DesktopUser = { id: "42", username: "iago", globalName: "Iago", avatarUrl: null };

let server: Server | null = null;

async function start(overrides: Partial<DesktopRouterDeps> = {}): Promise<string> {
  const deps: DesktopRouterDeps = {
    exchangeCode: async () => ({ access_token: "discord-token" }),
    fetchUser: async () => USER,
    locateVoice: async () => null,
    pairCodes: createPairCodes({ now: () => NOW }),
    now: () => NOW,
    secret: SECRET,
    ...overrides,
  };
  const app = express();
  app.use(express.json());
  app.use("/api/desktop", createDesktopRouter(deps));
  server = app.listen(0);
  await new Promise<void>((resolve) => server!.once("listening", () => resolve()));
  return `http://127.0.0.1:${(server.address() as AddressInfo).port}/api/desktop`;
}

afterEach(() => {
  server?.close();
  server = null;
});

function postLogin(base: string, body: unknown): Promise<Response> {
  return fetch(`${base}/login`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
}

describe("POST /api/desktop/login", () => {
  it("login returns a verifiable session for the Discord user", async () => {
    const base = await start();

    const response = await postLogin(base, { code: "abc" });
    const body = (await response.json()) as { session: string; user: DesktopUser };

    expect(response.status).toBe(200);
    expect(body.user).toEqual(USER);
    expect(verifySessionToken(body.session, NOW, SECRET)).toBe("42");
  });

  it("login rejects a missing code with 400", async () => {
    const base = await start();
    expect((await postLogin(base, {})).status).toBe(400);
  });

  it("login maps a Discord failure to 502", async () => {
    const base = await start({
      exchangeCode: async () => {
        throw new Error("discord down");
      },
    });
    expect((await postLogin(base, { code: "abc" })).status).toBe(502);
  });
});

describe("GET /api/desktop/voice", () => {
  const LOCATION: VoiceLocation = {
    guildId: "200",
    guildName: "Servidor dos Amigos",
    guildIconUrl: null,
    channelId: "999",
    channelName: "Jogando",
  };

  async function voiceAs(base: string, query = ""): Promise<Response> {
    const login = (await (await postLogin(base, { code: "abc" })).json()) as { session: string };
    return fetch(`${base}/voice${query}`, { headers: { Authorization: `Bearer ${login.session}` } });
  }

  it("voice returns the location for the session's user", async () => {
    const asked: string[] = [];
    const base = await start({
      locateVoice: async (userId) => {
        asked.push(userId);
        return LOCATION;
      },
    });

    const response = await voiceAs(base);

    expect(response.status).toBe(200);
    expect(await response.json()).toEqual({ location: LOCATION });
    expect(asked).toEqual(["42"]);
  });

  it("voice passes ?fresh=1 on as a fresh lookup", async () => {
    const asked: Array<boolean | undefined> = [];
    const base = await start({
      locateVoice: async (_userId, options) => {
        asked.push(options?.fresh);
        return null;
      },
    });

    await voiceAs(base);
    await voiceAs(base, "?fresh=1");

    expect(asked).toEqual([false, true]);
  });

  it("voice maps a failed lookup to 503", async () => {
    const base = await start({
      locateVoice: async () => {
        throw new VoiceLookupError("rate limited");
      },
    });

    const response = await voiceAs(base);

    expect(response.status).toBe(503);
    expect(await response.json()).toEqual({ error: "voice-lookup-failed" });
  });
});

describe("requireSession", () => {
  it("requireSession rejects a bad bearer with 401 invalid-session", async () => {
    const base = await start();

    const response = await fetch(`${base}/me`, { headers: { Authorization: "Bearer nope" } });

    expect(response.status).toBe(401);
    expect(await response.json()).toEqual({ error: "invalid-session" });
  });

  it("requireSession lets a valid session through", async () => {
    const base = await start();
    const login = (await (await postLogin(base, { code: "abc" })).json()) as { session: string };

    const response = await fetch(`${base}/me`, { headers: { Authorization: `Bearer ${login.session}` } });

    expect(response.status).toBe(200);
    expect(await response.json()).toEqual({ userId: "42" });
  });
});

describe("POST /pair-code", () => {
  it("gives a code for the session's account, keeping only a Discord avatar", async () => {
    const pairCodes = createPairCodes({ now: () => NOW, randomCode: () => "123456" });
    const base = await start({ pairCodes });
    const response = await fetch(`${base}/pair-code`, {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${createSessionToken("42", NOW, SECRET)}` },
      body: JSON.stringify({ user: { id: "999", username: "iago", globalName: "Iago", avatarUrl: "https://evil.example/x.png" } }),
    });

    expect(response.status).toBe(200);
    expect(((await response.json()) as { code: string }).code).toBe("123456");
    expect(pairCodes.redeem("123456")).toEqual({ ok: true, user: { id: "42", username: "iago", globalName: "Iago", avatarUrl: null } });
  });

  it("refuses without a session", async () => {
    const base = await start();
    const response = await fetch(`${base}/pair-code`, { method: "POST" });
    expect(response.status).toBe(401);
  });
});

describe("POST /pair-login", () => {
  it("swaps a code for a session of the account that made it", async () => {
    const pairCodes = createPairCodes({ now: () => NOW, randomCode: () => "654321" });
    pairCodes.issue(USER);
    const base = await start({ pairCodes });

    const response = await fetch(`${base}/pair-login`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ code: "654 321" }),
    });

    expect(response.status).toBe(200);
    const body = (await response.json()) as { session: string; user: DesktopUser };
    expect(body.user).toEqual(USER);
    expect(verifySessionToken(body.session, NOW, SECRET)).toBe("42");
  });

  it("refuses a wrong code", async () => {
    const base = await start();
    const response = await fetch(`${base}/pair-login`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ code: "000000" }),
    });
    expect(response.status).toBe(401);
  });
});
