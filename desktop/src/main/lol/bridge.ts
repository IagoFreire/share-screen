import { readFile, writeFile } from "node:fs/promises";
import type { LolAccount, LolClientMessage, LolRunePage, LolServerMessage, LolState } from "@screenshare-bot/shared";
import { parseCommand, runCommand } from "./commands";
import { createLcuRequest, findLcuCredentials, type LcuRequest } from "./lcu";
import { closedState, parseSavedAccount, readAccount, readLolState, readRunePages } from "./lolState";

/**
 * Runs in the main process for as long as the app does: watches the League client, accepts
 * matches by itself when asked to, and -- while logged in -- links the client to the same
 * account's phone through the relay's /lol socket.
 */

const POLL_INTERVAL_MS = 1000;
/** Rune pages change rarely; re-reading them every tick would be wasted work. */
const RUNES_EVERY_TICKS = 5;
const RECONNECT_DELAY_MS = 5000;
/** The logged-in account is read again this often while the client is open. */
const ACCOUNT_EVERY_MS = 2 * 60 * 1000;

export interface LolBridgeDeps {
  /** The relay's /lol socket URL. */
  relayUrl(): string;
  /** The signed desktop session, or null while logged out. */
  loadSession(): Promise<string | null>;
  settingsPath: string;
  /** Where the last logged-in account is kept, for the phone while the client is closed. */
  accountPath: string;
}

export interface LolBridge {
  start(): Promise<void>;
  /** Drops and reopens the relay connection after a login or logout. */
  reconnect(): void;
  stop(): void;
}

export function createLolBridge(deps: LolBridgeDeps): LolBridge {
  let autoAccept = false;
  let runePages: LolRunePage[] = [];
  let state: LolState = closedState(false);
  let request: LcuRequest | null = null;
  let socket: WebSocket | null = null;
  let pollTimer: ReturnType<typeof setTimeout> | null = null;
  let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  let stopped = false;
  let ticks = 0;
  let lastSent = "";
  let account: LolAccount | null = null;
  let accountReadAt = 0;
  let lastAccountSent = "";

  function send(message: LolClientMessage): void {
    if (socket?.readyState !== WebSocket.OPEN) return;
    socket.send(new TextEncoder().encode(JSON.stringify(message)));
  }

  function publish(): void {
    const serialized = JSON.stringify(state);
    if (serialized === lastSent || socket?.readyState !== WebSocket.OPEN) return;
    lastSent = serialized;
    send({ kind: "state", state });
  }

  function publishAccount(): void {
    const key = JSON.stringify(account);
    if (!account || key === lastAccountSent || socket?.readyState !== WebSocket.OPEN) return;
    lastAccountSent = key;
    send({ kind: "account", account });
  }

  async function refreshAccount(lcu: LcuRequest): Promise<void> {
    if (accountReadAt !== 0 && Date.now() - accountReadAt < ACCOUNT_EVERY_MS) return;
    const next = await readAccount(lcu);
    // Logging in to the client takes a moment: until it knows the account, ask again.
    if (!next) return;
    accountReadAt = Date.now();
    if (JSON.stringify(next) !== JSON.stringify(account)) {
      account = next;
      await writeFile(deps.accountPath, JSON.stringify(next)).catch((error: unknown) =>
        console.warn("Saving the LoL account failed:", error),
      );
    }
    publishAccount();
  }

  async function refresh(): Promise<void> {
    try {
      const credentials = await findLcuCredentials();
      if (!credentials) throw new Error("closed");
      request = createLcuRequest(credentials);
      if (ticks++ % RUNES_EVERY_TICKS === 0) runePages = await readRunePages(request);
      state = await readLolState(request, autoAccept, runePages);
      // Not knowing the account doesn't make the client closed.
      await refreshAccount(request).catch((error: unknown) => console.warn("Reading the LoL account failed:", error));
      if (autoAccept && state.readyCheck?.response === "None") await runCommand(request, { kind: "accept" });
    } catch {
      request = null;
      ticks = 0;
      runePages = [];
      // Read the account again as soon as the client is back (maybe with another one).
      accountReadAt = 0;
      state = closedState(autoAccept);
    }
    publish();
  }

  function schedulePoll(): void {
    if (stopped) return;
    pollTimer = setTimeout(() => void refresh().finally(schedulePoll), POLL_INTERVAL_MS);
  }

  async function handleCommand(raw: unknown): Promise<void> {
    const command = parseCommand(raw);
    if (!command) return;
    try {
      if (command.kind === "set-auto-accept") {
        autoAccept = command.enabled;
        await writeFile(deps.settingsPath, JSON.stringify({ autoAccept }));
      } else {
        if (!request) throw new Error("O cliente do LoL está fechado.");
        await runCommand(request, command);
      }
      ticks = 0; // re-read rune pages on the next refresh
      await refresh();
    } catch (error) {
      send({ kind: "error", message: `O cliente do LoL recusou: ${(error as Error).message}` });
    }
  }

  async function connect(): Promise<void> {
    const session = await deps.loadSession();
    if (stopped || !session) return;

    const next = new WebSocket(deps.relayUrl());
    next.binaryType = "arraybuffer";
    socket = next;
    next.addEventListener("open", () => {
      lastSent = "";
      lastAccountSent = "";
      send({ kind: "hello", role: "host", session });
      publish();
      publishAccount();
    });
    next.addEventListener("message", (event) => {
      try {
        const message = JSON.parse(new TextDecoder().decode(event.data as ArrayBuffer)) as LolServerMessage;
        if (message.kind === "command") void handleCommand(message.command);
      } catch (error) {
        console.error("Bad message from the relay's /lol socket:", error);
      }
    });
    next.addEventListener("close", () => {
      if (socket !== next) return; // replaced on purpose
      socket = null;
      if (!stopped) reconnectTimer = setTimeout(() => void connect(), RECONNECT_DELAY_MS);
    });
  }

  function disconnect(): void {
    if (reconnectTimer) clearTimeout(reconnectTimer);
    reconnectTimer = null;
    const previous = socket;
    socket = null;
    previous?.close();
  }

  return {
    async start() {
      try {
        const saved = JSON.parse(await readFile(deps.settingsPath, "utf8")) as { autoAccept?: unknown };
        autoAccept = saved.autoAccept === true;
      } catch {
        autoAccept = false; // first run
      }
      try {
        account = parseSavedAccount(await readFile(deps.accountPath, "utf8"));
      } catch {
        account = null; // the client was never open with Janja running
      }
      schedulePoll();
      await connect();
    },
    reconnect() {
      disconnect();
      void connect();
    },
    stop() {
      stopped = true;
      if (pollTimer) clearTimeout(pollTimer);
      disconnect();
    },
  };
}
