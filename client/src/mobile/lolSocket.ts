import type { LolClientMessage, LolCommand, LolMatchHistory, LolServerMessage, LolState } from "@screenshare-bot/shared";

/** The phone's side of the /lol socket, reconnecting for as long as the app is open. */

const RECONNECT_DELAY_MS = 2000;

export interface LolSocketHandlers {
  onState(state: LolState): void;
  /** The match history of the Riot account last logged in on the PC. */
  onHistory(history: LolMatchHistory): void;
  /** Whether the Janja app on the PC is connected. */
  onHost(online: boolean): void;
  onError(message: string): void;
  onUnauthorized(): void;
}

export function connectLol(url: string, session: string, handlers: LolSocketHandlers) {
  let socket: WebSocket | null = null;
  let closed = false;

  function send(message: LolClientMessage): void {
    socket?.send(new TextEncoder().encode(JSON.stringify(message)));
  }

  function open(): void {
    const next = new WebSocket(url);
    next.binaryType = "arraybuffer";
    socket = next;
    next.addEventListener("open", () => send({ kind: "hello", role: "remote", session }));
    next.addEventListener("message", (event) => {
      const message = JSON.parse(new TextDecoder().decode(event.data as ArrayBuffer)) as LolServerMessage;
      if (message.kind === "state") handlers.onState(message.state);
      else if (message.kind === "history") handlers.onHistory(message.history);
      else if (message.kind === "host") handlers.onHost(message.online);
      else if (message.kind === "error") handlers.onError(message.message);
      else if (message.kind === "unauthorized") {
        closed = true;
        handlers.onUnauthorized();
      }
    });
    next.addEventListener("close", () => {
      handlers.onHost(false);
      if (!closed) setTimeout(open, RECONNECT_DELAY_MS);
    });
  }

  open();

  return {
    command(command: LolCommand): void {
      if (socket?.readyState === WebSocket.OPEN) send({ kind: "command", command });
      else handlers.onError("Sem conexão com o servidor.");
    },
  };
}
