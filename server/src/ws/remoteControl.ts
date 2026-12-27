import type { RemoteControlEndReason, RemoteControlStateName } from "@screenshare-bot/shared";

/**
 * Who may drive a presenter's PC (docs/superpowers/specs/2026-12-18-controle-remoto-design.md):
 * per live, nobody or one connection in control, handed it by the presenter. Pure and generic
 * over the connection type, so the relay only wires sockets and messages to it.
 */

/** A viewer connection the presenter could hand control to. */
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
  /** An admin took control themselves: the presenter is told to accept without a grant. */
  admin?: boolean;
}

interface Holder<C> {
  conn: C;
  userId: string;
}

interface SlotState<C> {
  presenter: C | null;
  holder: Holder<C> | null;
}

export interface RemoteControl<C> {
  setAvailable(slot: number, available: boolean): void;
  /** The presenter hands control to one viewer, taking it from whoever had it. */
  grant(slot: number, presenter: C, userId: string, candidates: Requester<C>[]): RemoteControlChange<C>[];
  /** An admin viewer takes control of the live they watch, without the presenter handing it over. */
  take(slot: number, presenter: C, conn: C, userId: string, candidates: Requester<C>[]): RemoteControlChange<C>[];
  releaseByPresenter(slot: number): RemoteControlChange<C>[];
  releaseByConn(conn: C): RemoteControlChange<C>[];
  connGone(conn: C): RemoteControlChange<C>[];
  slotGone(slot: number): RemoteControlChange<C>[];
  canForward(slot: number, from: C): boolean;
  holderOf(slot: number): string | null;
  isAvailable(slot: number): boolean;
}

/** A viewer-list entry, marked for the presenter's "Dar controle" / "Tirar controle". */
export interface ControlMarks {
  canControl?: boolean;
  inControl?: boolean;
}

/**
 * Marks each person in the viewer list: `canControl` when one of their connections may be
 * handed control of the live they watch, `inControl` when they hold it.
 */
export function markControl<P extends { userId: string | null; slot: number | null }, C>(
  people: P[],
  viewers: Requester<C>[],
  control: Pick<RemoteControl<C>, "holderOf" | "isAvailable">,
): Array<P & ControlMarks> {
  return people.map((person) => {
    const { userId, slot } = person;
    if (userId === null || slot === null || !control.isAvailable(slot)) return person;
    const canControl = viewers.some((viewer) => viewer.userId === userId && canReceiveControl(viewer, slot));
    const inControl = control.holderOf(slot) === userId;
    return {
      ...person,
      ...(canControl ? { canControl: true } : {}),
      ...(inControl ? { inControl: true } : {}),
    };
  });
}

/** Whether `viewer` may be handed control of the live on `slot`. */
export function canReceiveControl<C>(viewer: Requester<C>, slot: number): boolean {
  return (
    viewer.verified &&
    !viewer.spectatorOnly &&
    !viewer.hidden &&
    !viewer.isPresenterOfSlot &&
    viewer.watchingSlot === slot
  );
}

/**
 * Whether `viewer` may take control of `slot` themselves. Like canReceiveControl, but a hidden
 * admin is allowed: taking control reveals them on the presenter's red bar anyway. The caller
 * (the relay) checks that the viewer is an admin before using this.
 */
export function canTakeControl<C>(viewer: Requester<C>, slot: number): boolean {
  return (
    viewer.verified && !viewer.spectatorOnly && !viewer.isPresenterOfSlot && viewer.watchingSlot === slot
  );
}

export function createRemoteControl<C>(): RemoteControl<C> {
  /** Only lives that announced remoteControl have an entry. */
  const slots = new Map<number, SlotState<C>>();

  function both(
    slot: number,
    state: SlotState<C>,
    holder: Holder<C>,
    next: RemoteControlStateName,
    reason?: RemoteControlEndReason,
    admin?: boolean,
  ): RemoteControlChange<C>[] {
    const changes: RemoteControlChange<C>[] = [];
    const base = { slot, state: next, userId: holder.userId, ...(reason ? { reason } : {}) };
    if (state.presenter !== null) {
      changes.push({ ...base, to: state.presenter, toPresenter: true, ...(admin ? { admin: true } : {}) });
    }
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

  return {
    setAvailable(slot, available) {
      if (available) {
        if (!slots.has(slot)) slots.set(slot, { presenter: null, holder: null });
      } else {
        slots.delete(slot);
      }
    },

    grant(slot, presenter, userId, candidates) {
      const state = slots.get(slot);
      const unavailable: RemoteControlChange<C>[] = [
        { slot, to: presenter, state: "ended", userId, reason: "unavailable", toPresenter: true },
      ];
      if (!state) return unavailable;
      const viewer = candidates.find((c) => c.userId === userId && canReceiveControl(c, slot));
      if (!viewer) return unavailable;
      if (state.holder?.conn === viewer.conn) return [];
      state.presenter = presenter;
      const changes = end(slot, "released");
      state.holder = { conn: viewer.conn, userId };
      return [...changes, ...both(slot, state, state.holder, "active")];
    },

    take(slot, presenter, conn, userId, candidates) {
      const state = slots.get(slot);
      if (!state) return []; // the live isn't offering control: nothing to take
      const viewer = candidates.find((c) => c.conn === conn && canTakeControl(c, slot));
      if (!viewer) return [];
      if (state.holder?.conn === conn) return []; // already in control
      state.presenter = presenter;
      const changes = end(slot, "released");
      state.holder = { conn, userId };
      return [...changes, ...both(slot, state, state.holder, "active", undefined, true)];
    },

    releaseByPresenter: (slot) => end(slot, "released"),
    releaseByConn: (conn) => endWhere((holder) => holder.conn === conn, "released"),
    connGone: (conn) => endWhere((holder) => holder.conn === conn, "left"),

    slotGone(slot) {
      const changes = end(slot, "left");
      slots.delete(slot);
      return changes;
    },

    canForward(slot, from) {
      return slots.get(slot)?.holder?.conn === from;
    },

    holderOf: (slot) => slots.get(slot)?.holder?.userId ?? null,
    isAvailable: (slot) => slots.has(slot),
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
