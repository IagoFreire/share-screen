import type { LolAccount, LolClientMessage, LolServerMessage, LolState } from "@screenshare-bot/shared";

/**
 * The /lol socket: pairs a Discord account's Janja app ("host") with its phones
 * ("remote"). Both prove the account with a signed session, and a command only ever
 * travels between connections of that same account -- whoever sends commands controls
 * the League client on that PC.
 */

export interface LolPeer {
  send(data: Uint8Array): void;
}

interface Account {
  /** The last one to connect is the active host; earlier ones take over if it leaves. */
  hosts: Map<LolPeer, LolState | null>;
  remotes: Set<LolPeer>;
}

export interface LolHub {
  handleMessage(peer: LolPeer, data: Uint8Array): void;
  handleClose(peer: LolPeer): void;
}

/** Whether a state is a match found that still waits for this player's answer. */
const awaitsAnswer = (state: LolState | null | undefined) => state?.readyCheck?.response === "None";

/**
 * `onMatchFound` runs once per match found on the account's PC, for a notification on
 * its phones (their app may well be closed then).
 */
export function createLolHub(
  verify: (session: string) => string | null,
  onMatchFound: (userId: string, state: LolState) => void = () => undefined,
): LolHub {
  const accounts = new Map<string, Account>();
  const peers = new Map<LolPeer, { userId: string; isHost: boolean }>();
  /**
   * The Riot account last logged in on each user's PC, kept after the PC goes offline so
   * the phone still shows its profile. Memory only: the PC sends it whenever it connects.
   */
  const riotAccounts = new Map<string, LolAccount>();

  function send(peer: LolPeer, message: LolServerMessage): void {
    peer.send(new TextEncoder().encode(JSON.stringify(message)));
  }

  function activeHost(account: Account): [LolPeer, LolState | null] | null {
    return [...account.hosts].at(-1) ?? null;
  }

  /** What a phone should be showing right now. */
  function describe(userId: string, account: Account, remote: LolPeer): void {
    const host = activeHost(account);
    send(remote, { kind: "host", online: host !== null });
    if (host?.[1]) send(remote, { kind: "state", state: host[1] });
    const riotAccount = riotAccounts.get(userId);
    if (riotAccount) send(remote, { kind: "account", account: riotAccount });
  }

  function join(peer: LolPeer, message: Extract<LolClientMessage, { kind: "hello" }>): void {
    if (peers.has(peer)) return;
    const userId = typeof message.session === "string" ? verify(message.session) : null;
    if (!userId) {
      send(peer, { kind: "unauthorized" });
      return;
    }
    const isHost = message.role === "host";
    const account = accounts.get(userId) ?? { hosts: new Map(), remotes: new Set<LolPeer>() };
    accounts.set(userId, account);
    peers.set(peer, { userId, isHost });

    if (isHost) {
      account.hosts.set(peer, null);
      account.remotes.forEach((remote) => describe(userId, account, remote));
    } else {
      account.remotes.add(peer);
      describe(userId, account, peer);
    }
  }

  return {
    handleMessage(peer, data) {
      const message = JSON.parse(new TextDecoder().decode(data)) as LolClientMessage | null;
      if (!message) return;
      if (message.kind === "hello") {
        join(peer, message);
        return;
      }

      const who = peers.get(peer);
      const account = who ? accounts.get(who.userId) : undefined;
      if (!who || !account) return;
      const isActiveHost = activeHost(account)?.[0] === peer;

      if (message.kind === "command" && !who.isHost) {
        const host = activeHost(account);
        if (host) send(host[0], { kind: "command", command: message.command });
        else send(peer, { kind: "error", message: "O Janja não está aberto no PC." });
      } else if (message.kind === "state" && who.isHost) {
        const before = account.hosts.get(peer);
        account.hosts.set(peer, message.state);
        if (isActiveHost && awaitsAnswer(message.state) && !awaitsAnswer(before)) onMatchFound(who.userId, message.state);
        if (isActiveHost) account.remotes.forEach((remote) => send(remote, { kind: "state", state: message.state }));
      } else if (message.kind === "account" && who.isHost) {
        riotAccounts.set(who.userId, message.account);
        account.remotes.forEach((remote) => send(remote, { kind: "account", account: message.account }));
      } else if (message.kind === "error" && isActiveHost) {
        account.remotes.forEach((remote) => send(remote, { kind: "error", message: String(message.message) }));
      }
    },

    handleClose(peer) {
      const who = peers.get(peer);
      if (!who) return;
      peers.delete(peer);
      const account = accounts.get(who.userId);
      if (!account) return;

      account.remotes.delete(peer);
      if (account.hosts.delete(peer)) account.remotes.forEach((remote) => describe(who.userId, account, remote));
      if (account.hosts.size === 0 && account.remotes.size === 0) accounts.delete(who.userId);
    },
  };
}
