import { readFile, writeFile } from "node:fs/promises";
import type {
  LolClientMessage,
  LolMatch,
  LolMatchHistory,
  LolRunePage,
  LolServerMessage,
  LolState,
} from "@screenshare-bot/shared";
import { parseCommand, runCommand } from "./commands";
import { createLcuRequest, findLcuCredentials, type LcuRequest } from "./lcu";
import { closedState, readLolState, readRunePages } from "./lolState";
import { parseSavedHistory, readMatchHistory } from "./matchHistory";

/**
 * Runs in the main process for as long as the app does: watches the League client, accepts
 * matches by itself when asked to, and -- while logged in -- links the client to the same
 * account's phone through the relay's /lol socket.
 */

const POLL_INTERVAL_MS = 1000;
/** Rune pages change rarely; re-reading them every tick would be wasted work. */
const RUNES_EVERY_TICKS = 5;
const RECONNECT_DELAY_MS = 5000;
/** The match history is read again this often while the client is open... */
const HISTORY_EVERY_MS = 2 * 60 * 1000;
/** ...and as soon as the client reaches one of these phases, when a game may just have ended. */
const AFTER_GAME_PHASES = new Set(["EndOfGame", "Lobby", "None"]);
/** When a read fails or the client doesn't know the account yet: wait this long, doubling each time. */
const HISTORY_RETRY_FIRST_MS = 5000;

/** A history's content, leaving out when it was read: unchanged games aren't sent again. */
const historyKey = (history: LolMatchHistory | null) => JSON.stringify(history && { ...history, updatedAt: 0 });

export interface LolBridgeDeps {
  /** The relay's /lol socket URL. */
  relayUrl(): string;
  /** The signed desktop session, or null while logged out. */
  loadSession(): Promise<string | null>;
  settingsPath: string;
  /** Where the last account's match history is kept, for the phone while the client is closed. */
  historyPath: string;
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
  let history: LolMatchHistory | null = null;
  const historyCache = new Map<string, LolMatch>();
  let historyReadAt = 0;
  const historyFailures = new Map<string, number>();
  /** No read before this time, after a failed or empty one. */
  let historyRetryAt = 0;
  let historyRetryDelay = HISTORY_RETRY_FIRST_MS;
  let historyBusy = false;
  let lastPhase = "";
  let lastHistorySent = "";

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

  function publishHistory(): void {
    const key = historyKey(history);
    if (!history || key === lastHistorySent || socket?.readyState !== WebSocket.OPEN) return;
    lastHistorySent = key;
    send({ kind: "history", history });
  }

  /** In the background: a first read goes through up to 20 games and must not hold up the state. */
  function refreshHistory(lcu: LcuRequest, phase: string): void {
    const enteredAfterGame = phase !== lastPhase && AFTER_GAME_PHASES.has(phase);
    lastPhase = phase;
    const due = historyReadAt === 0 || enteredAfterGame || Date.now() - historyReadAt > HISTORY_EVERY_MS;
    if (!due || historyBusy || Date.now() < historyRetryAt) return;
    historyBusy = true;
    const retryLater = () => {
      historyRetryAt = Date.now() + historyRetryDelay;
      historyRetryDelay = Math.min(historyRetryDelay * 2, HISTORY_EVERY_MS);
    };
    void readMatchHistory(lcu, historyCache, Date.now(), historyFailures)
      .then(async (next) => {
        // Logging in to the client takes a moment: until it knows the account, ask again later.
        if (!next) return retryLater();
        historyReadAt = Date.now();
        historyRetryAt = 0;
        historyRetryDelay = HISTORY_RETRY_FIRST_MS;
        const changed = historyKey(next) !== historyKey(history);
        history = next;
        if (changed) await writeFile(deps.historyPath, JSON.stringify(next));
        publishHistory();
      })
      .catch((error: unknown) => {
        console.warn("Reading the LoL match history failed:", error);
        retryLater();
      })
      .finally(() => (historyBusy = false));
  }

  async function refresh(): Promise<void> {
    try {
      const credentials = await findLcuCredentials();
      if (!credentials) throw new Error("closed");
      request = createLcuRequest(credentials);
      if (ticks++ % RUNES_EVERY_TICKS === 0) runePages = await readRunePages(request);
      state = await readLolState(request, autoAccept, runePages);
      refreshHistory(request, state.phase);
      if (autoAccept && state.readyCheck?.response === "None") await runCommand(request, { kind: "accept" });
    } catch {
      request = null;
      ticks = 0;
      runePages = [];
      // Read the history again as soon as the client is back (maybe with another account).
      historyReadAt = 0;
      lastPhase = "";
      historyRetryAt = 0;
      historyRetryDelay = HISTORY_RETRY_FIRST_MS;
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
      lastHistorySent = "";
      send({ kind: "hello", role: "host", session });
      publish();
      publishHistory();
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
        history = parseSavedHistory(await readFile(deps.historyPath, "utf8"));
      } catch {
        history = null; // no game read yet on this PC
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
