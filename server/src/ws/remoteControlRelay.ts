import type { ControlMessage } from "@screenshare-bot/shared";
import { isRemoteInputEvent, REMOTE_INPUT_PER_SECOND, REMOTE_REQUEST_TIMEOUT_MS } from "@screenshare-bot/shared";
import { createRateLimiter, createRemoteControl, type RemoteControlChange, type Requester } from "./remoteControl.js";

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
  resolveName(userId: string): Promise<string | null>;
  now(): number;
  /** Runs `fn` once after the request timeout. */
  schedule(fn: () => void, delayMs: number): void;
}

export interface RemoteControlRelay<C> {
  setAvailable(slot: number, available: boolean): void;
  onRequest(conn: C, slot: number): void;
  onAnswer(conn: C, userId: string, allow: boolean): void;
  onRelease(conn: C): void;
  onInput(conn: C, event: unknown): void;
  onConnGone(conn: C): void;
  onSlotGone(slot: number): void;
}

export function createRemoteControlRelay<C>(ports: RemoteControlPorts<C>): RemoteControlRelay<C> {
  const control = createRemoteControl<C>({ now: ports.now });
  const limiters = new Map<C, { allow(): boolean }>();

  function deliver(changes: RemoteControlChange<C>[]): void {
    for (const change of changes) {
      ports.send(change.to, {
        kind: "remote-control-state",
        slot: change.slot,
        state: change.state,
        userId: change.userId,
        ...(change.reason ? { reason: change.reason } : {}),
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

    onRequest(conn, slot) {
      const requester = ports.requesterOf(conn);
      const presenter = ports.presenterOf(slot);
      if (!requester || presenter === undefined) return;
      const changes = control.request(slot, requester, presenter);
      deliver(changes);
      if (!changes.some((change) => change.state === "pending")) return;
      ports.schedule(() => deliver(control.expire()), REMOTE_REQUEST_TIMEOUT_MS + 50);
      const asked = control.pendingOn(slot);
      ports
        .resolveName(requester.userId)
        .catch(() => null)
        .then((name) => {
          if (asked !== null && control.pendingOn(slot) === asked) {
            ports.send(presenter, { kind: "remote-control-requested", userId: requester.userId, name });
          }
        });
    },

    onAnswer(conn, userId, allow) {
      const slot = ports.slotPresentedBy(conn);
      if (slot !== null) deliver(control.answer(slot, userId, allow));
    },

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
