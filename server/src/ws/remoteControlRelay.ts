import type { ControlMessage } from "@screenshare-bot/shared";
import { isRemoteInputEvent, REMOTE_INPUT_PER_SECOND } from "@screenshare-bot/shared";
import {
  type ControlMarks,
  createRateLimiter,
  createRemoteControl,
  markControl,
  type RemoteControlChange,
  type Requester,
} from "./remoteControl.js";

/**
 * The relay's side of remote control: turns the room's messages into remoteControl.ts
 * calls and its changes into messages. Everything socket-shaped comes in through ports,
 * so it is tested without a server. One per room.
 */
export interface RemoteControlPorts<C> {
  send(to: C, message: ControlMessage): void;
  presenterOf(slot: number): C | undefined;
  /** The slot this connection presents on, or null. */
  slotPresentedBy(conn: C): number | null;
  /** What the relay knows about a viewer connection, or null when it isn't one. */
  requesterOf(conn: C): Requester<C> | null;
  /** Every viewer connection of the room, to find the one a grant names. */
  viewers(): Requester<C>[];
  now(): number;
}

export interface RemoteControlRelay<C> {
  setAvailable(slot: number, available: boolean): void;
  onGrant(conn: C, userId: string): void;
  /** An admin viewer takes control of the live they watch, no presenter grant needed. */
  onTake(conn: C): void;
  /** The viewer list's people, marked for "Dar controle" (see markControl). */
  markPeople<P extends { userId: string | null; slot: number | null }>(people: P[]): Array<P & ControlMarks>;
  onRelease(conn: C): void;
  onInput(conn: C, event: unknown): void;
  onConnGone(conn: C): void;
  onSlotGone(slot: number): void;
}

export function createRemoteControlRelay<C>(ports: RemoteControlPorts<C>): RemoteControlRelay<C> {
  const control = createRemoteControl<C>();
  const limiters = new Map<C, { allow(): boolean }>();

  function deliver(changes: RemoteControlChange<C>[]): void {
    for (const change of changes) {
      ports.send(change.to, {
        kind: "remote-control-state",
        slot: change.slot,
        state: change.state,
        userId: change.userId,
        ...(change.reason ? { reason: change.reason } : {}),
        ...(change.admin ? { admin: true } : {}),
      });
      if (change.state === "ended" && !change.toPresenter) limiters.delete(change.to);
    }
  }

  function slotControlledBy(conn: C): number | null {
    const watching = ports.requesterOf(conn)?.watchingSlot ?? null;
    return watching !== null && control.canForward(watching, conn) ? watching : null;
  }

  return {
    setAvailable: (slot, available) => control.setAvailable(slot, available),

    onGrant(conn, userId) {
      const slot = ports.slotPresentedBy(conn);
      if (slot !== null) deliver(control.grant(slot, conn, userId, ports.viewers()));
    },

    onTake(conn) {
      const requester = ports.requesterOf(conn);
      const slot = requester?.watchingSlot ?? null;
      if (!requester || slot === null) return;
      const presenter = ports.presenterOf(slot);
      if (presenter === undefined) return;
      deliver(control.take(slot, presenter, conn, requester.userId, ports.viewers()));
    },

    markPeople: (people) => markControl(people, ports.viewers(), control),

    onRelease(conn) {
      const slot = ports.slotPresentedBy(conn);
      deliver(slot !== null ? control.releaseByPresenter(slot) : control.releaseByConn(conn));
    },

    onInput(conn, event) {
      const slot = slotControlledBy(conn);
      if (slot === null || !isRemoteInputEvent(event)) return;
      let limiter = limiters.get(conn);
      if (!limiter) {
        limiter = createRateLimiter(REMOTE_INPUT_PER_SECOND, ports.now);
        limiters.set(conn, limiter);
      }
      if (!limiter.allow()) return;
      const presenter = ports.presenterOf(slot);
      if (presenter !== undefined) ports.send(presenter, { kind: "remote-input", event });
    },

    onConnGone(conn) {
      limiters.delete(conn);
      deliver(control.connGone(conn));
    },

    onSlotGone: (slot) => deliver(control.slotGone(slot)),
  };
}
