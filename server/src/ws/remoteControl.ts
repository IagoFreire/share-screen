import type { RemoteControlEndReason, RemoteControlStateName } from "@screenshare-bot/shared";
import { REMOTE_REQUEST_TIMEOUT_MS } from "@screenshare-bot/shared";

/**
 * Who may drive a presenter's PC (docs/superpowers/specs/2026-12-18-controle-remoto-design.md):
 * per live, nobody, one pending request, or one connection in control. Pure and generic
 * over the connection type, so the relay only wires sockets and messages to it.
 */

export interface Requester<C> {
  conn: C;
  userId: string;
  /** The user id came from a signed Janja login, not the client's word. */
  verified: boolean;
  watchingSlot: number | null;
  spectatorOnly: boolean;
  hidden: boolean;
  isPresenterOfSlot: boolean;
}

/** One message to send: `to` gets remote-control-state with these fields. */
export interface RemoteControlChange<C> {
  slot: number;
  to: C;
  state: RemoteControlStateName;
  userId: string;
  reason?: RemoteControlEndReason;
  toPresenter: boolean;
}

interface Holder<C> {
  phase: "pending" | "active";
  conn: C;
  userId: string;
  since: number;
}

interface SlotState<C> {
  presenter: C | null;
  holder: Holder<C> | null;
}

export interface RemoteControl<C> {
  setAvailable(slot: number, available: boolean): void;
  request(slot: number, requester: Requester<C>, presenter: C): RemoteControlChange<C>[];
  answer(slot: number, userId: string, allow: boolean): RemoteControlChange<C>[];
  releaseByPresenter(slot: number): RemoteControlChange<C>[];
  releaseByConn(conn: C): RemoteControlChange<C>[];
  connGone(conn: C): RemoteControlChange<C>[];
  slotGone(slot: number): RemoteControlChange<C>[];
  expire(): RemoteControlChange<C>[];
  canForward(slot: number, from: C): boolean;
  hasPending(): boolean;
  /** The pending request on `slot` right now, compared by identity to spot a stale one. */
  pendingOn(slot: number): object | null;
}

export function createRemoteControl<C>(opts: { now: () => number; timeoutMs?: number }): RemoteControl<C> {
  const timeoutMs = opts.timeoutMs ?? REMOTE_REQUEST_TIMEOUT_MS;
  /** Only lives that announced remoteControl have an entry. */
  const slots = new Map<number, SlotState<C>>();

  function both(
    slot: number,
    state: SlotState<C>,
    holder: Holder<C>,
    next: RemoteControlStateName,
    reason?: RemoteControlEndReason,
  ): RemoteControlChange<C>[] {
    const changes: RemoteControlChange<C>[] = [];
    const base = { slot, state: next, userId: holder.userId, ...(reason ? { reason } : {}) };
    if (state.presenter !== null) changes.push({ ...base, to: state.presenter, toPresenter: true });
    changes.push({ ...base, to: holder.conn, toPresenter: false });
    return changes;
  }

  function end(slot: number, reason: RemoteControlEndReason): RemoteControlChange<C>[] {
    const state = slots.get(slot);
    if (!state?.holder) return [];
    const holder = state.holder;
    state.holder = null;
    return both(slot, state, holder, "ended", reason);
  }

  function endWhere(match: (holder: Holder<C>) => boolean, reason: RemoteControlEndReason): RemoteControlChange<C>[] {
    const changes: RemoteControlChange<C>[] = [];
    for (const [slot, state] of slots) {
      if (state.holder && match(state.holder)) changes.push(...end(slot, reason));
    }
    return changes;
  }

  function refuse(slot: number, requester: Requester<C>, reason: RemoteControlEndReason): RemoteControlChange<C>[] {
    return [{ slot, to: requester.conn, state: "ended", userId: requester.userId, reason, toPresenter: false }];
  }

  return {
    setAvailable(slot, available) {
      if (available) {
        if (!slots.has(slot)) slots.set(slot, { presenter: null, holder: null });
      } else {
        slots.delete(slot);
      }
    },

    request(slot, requester, presenter) {
      const state = slots.get(slot);
      const eligible =
        state !== undefined &&
        requester.verified &&
        !requester.spectatorOnly &&
        !requester.hidden &&
        !requester.isPresenterOfSlot &&
        requester.watchingSlot === slot;
      if (!state || !eligible) return refuse(slot, requester, "unavailable");
      if (state.holder) return refuse(slot, requester, "busy");
      state.presenter = presenter;
      state.holder = { phase: "pending", conn: requester.conn, userId: requester.userId, since: opts.now() };
      return both(slot, state, state.holder, "pending");
    },

    answer(slot, userId, allow) {
      const state = slots.get(slot);
      const holder = state?.holder;
      if (!state || !holder || holder.phase !== "pending" || holder.userId !== userId) return [];
      if (!allow) return end(slot, "denied");
      holder.phase = "active";
      return both(slot, state, holder, "active");
    },

    releaseByPresenter: (slot) => end(slot, "released"),
    releaseByConn: (conn) => endWhere((holder) => holder.conn === conn, "released"),
    connGone: (conn) => endWhere((holder) => holder.conn === conn, "left"),

    slotGone(slot) {
      const changes = end(slot, "left");
      slots.delete(slot);
      return changes;
    },

    expire() {
      const deadline = opts.now() - timeoutMs;
      return endWhere((holder) => holder.phase === "pending" && holder.since < deadline, "expired");
    },

    canForward(slot, from) {
      const holder = slots.get(slot)?.holder;
      return holder?.phase === "active" && holder.conn === from;
    },

    pendingOn(slot) {
      const holder = slots.get(slot)?.holder;
      return holder?.phase === "pending" ? holder : null;
    },

    hasPending() {
      for (const state of slots.values()) if (state.holder?.phase === "pending") return true;
      return false;
    },
  };
}

/** At most `perSecond` events in any one-second window (a fixed window, reset each second). */
export function createRateLimiter(perSecond: number, now: () => number): { allow(): boolean } {
  let windowStart = now();
  let count = 0;
  return {
    allow() {
      const time = now();
      if (time - windowStart >= 1000) {
        windowStart = time;
        count = 0;
      }
      count += 1;
      return count <= perSecond;
    },
  };
}
