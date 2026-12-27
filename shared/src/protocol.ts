/**
 * Binary WebSocket frame protocol shared by client and server.
 *
 * Wire format (all multi-byte fields little-endian):
 *   [1 byte  slot     ] which track this frame belongs to (see SLOT_* constants)
 *   [1 byte  type      ] FrameType
 *   [8 bytes timestamp ] capture/send time, ms since epoch (double, for A/V sync)
 *   [4 bytes clock     ] monotonically increasing per-slot sequence number (uint32)
 *   [1 byte  flags     ] bit 0 = keyFrame (video only), bits 1-2 = simulcast layer (video),
 *                        bits 3-7 = audio mix variant (audio; see AudioVariant)
 *   [N bytes payload   ] raw encoded chunk (H.264 Annex B video, Opus audio) or UTF-8 JSON for control
 *
 * Header is fixed at 15 bytes; everything after is the payload.
 */

export const FRAME_HEADER_BYTES = 15;

const FLAG_KEYFRAME = 0b0000_0001;
/** Bits 1-2: simulcast layer (0 = best). Senders that predate simulcast leave them 0. */
const LAYER_SHIFT = 1;
const LAYER_MASK = 0b0000_0110;
/** Bits 3-7 of an audio frame: which mix it carries (0 = every app; see AudioVariant). */
const VARIANT_SHIFT = 3;
const VARIANT_MASK = 0b1111_1000;

export enum FrameType {
  Video = 0,
  Audio = 1,
  Control = 2,
}

/** Reserved slot numbers. A room currently supports a single presenter. */
export const SLOT_PRESENTER = 0;
/** Slots >= SLOT_VIEWER_BASE are assigned per-connection when needed (rarely used for uplink). */
export const SLOT_VIEWER_BASE = 1;

export interface FrameHeader {
  slot: number;
  type: FrameType;
  timestamp: number;
  clock: number;
  /** Only meaningful for FrameType.Video; ignored for audio/control. */
  keyFrame?: boolean;
  /** Simulcast layer of a video frame, 0 (best) to 3; 0 when the sender sends one. */
  layer?: number;
  /** Mix variant of an audio frame (AudioVariant.id); 0, every app, from older senders. */
  variant?: number;
}

export interface EncodedFrame extends FrameHeader {
  payload: Uint8Array;
}

export function encodeFrame(header: FrameHeader, payload: Uint8Array): Uint8Array {
  const buffer = new Uint8Array(FRAME_HEADER_BYTES + payload.byteLength);
  const view = new DataView(buffer.buffer);

  view.setUint8(0, header.slot);
  view.setUint8(1, header.type);
  view.setFloat64(2, header.timestamp, true);
  view.setUint32(10, header.clock >>> 0, true);
  view.setUint8(
    14,
    (header.keyFrame ? FLAG_KEYFRAME : 0) |
      (((header.layer ?? 0) << LAYER_SHIFT) & LAYER_MASK) |
      (((header.variant ?? 0) << VARIANT_SHIFT) & VARIANT_MASK),
  );

  buffer.set(payload, FRAME_HEADER_BYTES);
  return buffer;
}

export function decodeFrame(data: ArrayBuffer | Uint8Array): EncodedFrame {
  const bytes = data instanceof Uint8Array ? data : new Uint8Array(data);
  if (bytes.byteLength < FRAME_HEADER_BYTES) {
    throw new Error(`frame too short: ${bytes.byteLength} bytes`);
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const flags = view.getUint8(14);

  return {
    slot: view.getUint8(0),
    type: view.getUint8(1) as FrameType,
    timestamp: view.getFloat64(2, true),
    clock: view.getUint32(10, true),
    keyFrame: (flags & FLAG_KEYFRAME) !== 0,
    layer: (flags & LAYER_MASK) >> LAYER_SHIFT,
    variant: (flags & VARIANT_MASK) >> VARIANT_SHIFT,
    payload: bytes.subarray(FRAME_HEADER_BYTES),
  };
}

// ---- Control-channel messages (sent as FrameType.Control, JSON-encoded UTF-8 payload) ----

/**
 * Actual parameters of the presenter's Opus stream. The viewer's AudioDecoder must be
 * configured with exactly these -- assuming 48kHz stereo silently breaks playback when
 * the captured source is mono (common for Windows system audio).
 * `null` means the presenter is sharing without audio.
 */
export interface AudioParams {
  sampleRate: number;
  channels: number;
}

/**
 * What the desktop app's audio helper says about each app it could put in the live
 * (see audio-helper's report_status): "ok" captured and sounding, "covered" heard
 * through a parent process's capture, "quiet" captured but silent right now, "muted"
 * playing yet its capture is silent, "silent" a parent dropped for staying silent while
 * an app inside it played (its apps are captured on their own), "failed" a capture that
 * errored, "disabled" taken out of the live by an admin (set-app-audio-disabled). Shown
 * to admins in the stats overlay.
 */
export type AppAudioState = "ok" | "covered" | "quiet" | "muted" | "silent" | "failed" | "disabled";

export interface AppAudioStatus {
  apps: Array<{ exe: string; state: AppAudioState }>;
}

/**
 * What play-alert plays at the presenter: the door knock, or Windows' "device
 * connected" / "device disconnected" sounds. Missing means the knock (older clients).
 */
export type AlertSound = "knock" | "usb-in" | "usb-out";
export const ALERT_SOUNDS: readonly AlertSound[] = ["knock", "usb-in", "usb-out"];

export function isAlertSound(value: unknown): value is AlertSound {
  return ALERT_SOUNDS.includes(value as AlertSound);
}

/** A bare executable name, never a path or a list -- what per-app audio is keyed by. */
const APP_EXE_NAME_PATTERN = /^[^\\/:*?"<>|,\r\n]{1,100}\.exe$/i;

/** An app an admin may take out of a live (set-app-audio-disabled), as the helper names it. */
export function isAppExeName(value: unknown): value is string {
  return typeof value === "string" && APP_EXE_NAME_PATTERN.test(value);
}

/**
 * Muting an app of a live only for yourself. A desktop presenter's sound is the mix of
 * every app it captures; a viewer can't take one out of a mix, so the presenter makes
 * the mixes: variant 0 has every app (what older viewers play), and each distinct set
 * of apps some viewer muted gets a variant of its own, without them. The relay hands
 * the presenter the sets in use (audio-variants) and gives every viewer only its own
 * variant's frames, so a viewer still receives one stream.
 */
export interface AudioVariant {
  /** 1 to MAX_AUDIO_VARIANTS; carried in audio frames' flags. */
  id: number;
  /** Exe names left out of this mix, lower case, sorted. */
  muted: string[];
}

/** Mix variants a presenter makes at most; viewers past it hear every app. */
export const MAX_AUDIO_VARIANTS = 8;
/** Apps one viewer can mute at once. */
export const MAX_MUTED_APPS = 16;
/** Apps a broadcast lists for muting. */
export const MAX_AUDIO_APPS = 32;

/**
 * One live broadcast within a room. A room supports several at once (up to
 * MAX_PRESENTERS_PER_ROOM), each pinned to the frame header's `slot` field, and every
 * viewer picks exactly one to watch at a time -- so egress stays "viewers x bitrate"
 * regardless of how many people are broadcasting.
 */
/** One simulcast version of a broadcast; `layer` 0 is the best. */
export interface LayerInfo {
  layer: number;
  height: number;
  framerate: number;
}

export interface StreamInfo {
  /** Which frame slot carries this broadcast; assigned by the server, never the client. */
  slot: number;
  presenterId: string | null;
  audio: AudioParams | null;
  /** Simulcast versions on offer; absent for single-version senders (the browser tab). */
  layers?: LayerInfo[];
  /**
   * The apps a viewer can mute for themselves (AudioVariant), by exe name. Absent when
   * the presenter can't make per-viewer mixes (the browser tab, the whole-PC sound).
   */
  audioApps?: string[];
  /**
   * Nobody but the presenter is watching, so the presenter sends nothing (see
   * audience-changed). Picking it brings it back within a keyframe.
   */
  paused?: boolean;
  /**
   * Extra loudness an admin set for this broadcast, as a multiplier (1 = as sent, up to
   * MAX_STREAM_GAIN); every viewer plays it at their own volume times this. Absent at 1.
   */
  gain?: number;
  /** The presenter (the Janja desktop app) can hand a viewer control of its PC. */
  remoteControl?: boolean;
}

/**
 * One live broadcast anywhere on this relay, for the broadcast list.
 *
 * Names are resolved server-side through the bot token and are null whenever that
 * lookup isn't possible (no token configured, bot not in that guild, API hiccup); the
 * ids are always present so the UI can fall back to them rather than showing nothing.
 */
export interface ActiveBroadcast {
  /** Voice channel id, which is what a room is keyed by -- or voiceLiveRoomId() for a desktop voice room. */
  roomId: string;
  guildId: string | null;
  guildName: string | null;
  channelName: string | null;
  slot: number;
  presenterId: string | null;
  presenterName: string | null;
  /** Viewers in that room, across all of its broadcasts. */
  viewerCount: number;
}

/**
 * One person in a room, for the viewer list. A user's several connections (the
 * Activity plus a browser tab, the desktop app's player plus its capture side) are one
 * entry. `name` is resolved like ActiveBroadcast's and null when that isn't possible;
 * `userId` is null for a connection that never said who it is.
 */
export interface RoomViewer {
  userId: string | null;
  name: string | null;
  /** The broadcast they receive; null when they watch none. */
  slot: number | null;
  /**
   * Their Janja desktop app watches `slot`, whose presenter can hand them control
   * ("Dar controle"). Absent otherwise.
   */
  canControl?: boolean;
  /** They control the PC of the presenter on `slot` right now. */
  inControl?: boolean;
}

/** The Discord account a desktop-app session belongs to, as the app displays it. */
export interface DesktopUser {
  id: string;
  username: string;
  globalName: string | null;
  avatarUrl: string | null;
}

/** The voice channel a desktop user is in right now (GET /api/desktop/voice). */
export interface VoiceLocation {
  guildId: string;
  guildName: string | null;
  guildIconUrl: string | null;
  channelId: string;
  channelName: string | null;
}

/** POST /api/desktop/login response: a signed session plus who it belongs to. */
export interface DesktopLoginResponse {
  session: string;
  user: DesktopUser;
}

/**
 * Remote control (see docs/superpowers/specs/2026-12-18-controle-remoto-design.md): a
 * desktop presenter hands one viewer the drive of their mouse and keyboard over the
 * shared area. Coordinates are 0..1 over the transmitted picture; the relay forwards
 * these only from the connection the presenter chose, and the presenter's app checks again.
 */
export type RemoteMouseButton = "left" | "right" | "middle";
export type RemoteInputEvent =
  | { t: "move"; x: number; y: number }
  | { t: "button"; button: RemoteMouseButton; down: boolean; x: number; y: number }
  | { t: "wheel"; dx: number; dy: number }
  | { t: "key"; key: string; down: boolean }
  | { t: "text"; text: string }
  | { t: "modifiers"; ctrl: boolean; shift: boolean; alt: boolean };

export type RemoteControlEndReason = "released" | "left" | "unavailable";
export type RemoteControlStateName = "active" | "ended";

export const MAX_REMOTE_TEXT = 32;
export const MAX_REMOTE_KEY_NAME = 24;
/** Wheel lines one event may scroll, either way. */
export const MAX_REMOTE_WHEEL = 20;
export const REMOTE_INPUT_PER_SECOND = 240;

const REMOTE_BUTTONS: readonly string[] = ["left", "right", "middle"];

function isUnit(value: unknown): boolean {
  return typeof value === "number" && Number.isFinite(value) && value >= 0 && value <= 1;
}

function isWheel(value: unknown): boolean {
  return typeof value === "number" && Number.isFinite(value) && Math.abs(value) <= MAX_REMOTE_WHEEL;
}

function isShortString(value: unknown, max: number): boolean {
  return typeof value === "string" && value.length > 0 && value.length <= max;
}

export function isRemoteInputEvent(value: unknown): value is RemoteInputEvent {
  if (typeof value !== "object" || value === null) return false;
  const event = value as Record<string, unknown>;
  switch (event.t) {
    case "move":
      return isUnit(event.x) && isUnit(event.y);
    case "button":
      return (
        REMOTE_BUTTONS.includes(event.button as string) &&
        typeof event.down === "boolean" &&
        isUnit(event.x) &&
        isUnit(event.y)
      );
    case "wheel":
      return isWheel(event.dx) && isWheel(event.dy);
    case "key":
      return isShortString(event.key, MAX_REMOTE_KEY_NAME) && typeof event.down === "boolean";
    case "text":
      return isShortString(event.text, MAX_REMOTE_TEXT);
    case "modifiers":
      return typeof event.ctrl === "boolean" && typeof event.shift === "boolean" && typeof event.alt === "boolean";
    default:
      return false;
  }
}

export type ControlMessage =
  /**
   * `userId` lets the server verify that a stop request comes from the presenter.
   * `guildId` is required (alongside `userId`) for the optional bot-token voice
   * membership check -- without it, verification is skipped for that connection even
   * if DISCORD_BOT_TOKEN is configured.
   *
   * `session` (desktop app only) is a signed login; when present the server takes the
   * user id from it and ignores `userId`, and an invalid one is refused outright.
   * `presenterOnly` marks a connection that only broadcasts (the desktop app's capture
   * side), so it doesn't pause the same user's player connection. It also watches
   * nothing, as does a join with `watchNothing` (a viewer who left the live before
   * reconnecting); any other join starts on the lowest live broadcast. `hidden` joins
   * as set-hidden would, and is ignored the same way for anyone but an admin.
   */
  | {
      kind: "join";
      roomId: string;
      userId: string | null;
      guildId: string | null;
      session?: string | null;
      presenterOnly?: boolean;
      watchNothing?: boolean;
      hidden?: boolean;
    }
  /**
   * Admin -> server: watch without being seen. A hidden connection is left out of the
   * viewer list and every count, and presenters aren't told about it (audience-changed's
   * `shown*`), though it still receives everything. The relay checks the admin itself.
   */
  | { kind: "set-hidden"; hidden: boolean }
  | {
      kind: "joined";
      roomId: string;
      /** Every broadcast currently live in the room; empty when nobody is presenting. */
      streams: StreamInfo[];
      viewerCount: number;
      /** Whether this connection may end other people's broadcasts (ADMIN_USER_IDS).
       *  Purely so the UI knows whether to offer the control -- the server re-checks
       *  on every request and never trusts the client's word for it. */
      isAdmin: boolean;
    }
  /** Sent by the presenter tab (present.html). `presenterId` is the Discord user id
   *  so the Activity can tell "someone is presenting" from "*I* am presenting". */
  | {
      kind: "start-presenting";
      presenterId: string | null;
      audio: AudioParams | null;
      layers?: LayerInfo[];
      /** The presenter makes mixes without the apps viewers muted (AudioVariant). */
      audioVariants?: boolean;
      /** This presenter can let a viewer control its PC (only the Janja desktop app). */
      remoteControl?: boolean;
    }
  /** Server -> presenter tab: which slot was allocated. The tab must stamp this on every
   *  frame it sends; the relay overwrites it anyway, but matching avoids confusion. */
  | { kind: "presenting-started"; slot: number }
  | { kind: "stop-presenting" }
  /**
   * Activity -> server -> presenter socket: asks a presenting tab to stop, so the user
   * can end a broadcast from inside Discord instead of hunting for the browser tab that
   * is actually doing the capture.
   *
   * `slot` targets someone else's broadcast and is honoured only for an admin; omitted,
   * it means "end my own", which anyone may do.
   */
  | { kind: "request-stop-presenting"; slot?: number }
  /**
   * Activity -> server: "Compartilhar tela" wants to go live from this user's Janja app
   * instead of a browser tab. The relay asks every Janja signed in as this user (on the
   * /voice socket) to open its transmit window for this room, then answers with
   * open-in-desktop-result; `opened: false` means no Janja is open, so the Activity
   * falls back to present.html.
   */
  | { kind: "open-in-desktop" }
  | { kind: "open-in-desktop-result"; opened: boolean }
  /** Broadcast whenever a stream starts or stops, replacing the whole list so viewers
   *  never have to reconstruct it from deltas. */
  | { kind: "streams-changed"; streams: StreamInfo[] }
  /** Client -> server: watch this slot and stop receiving whatever it was watching.
   *  A viewer receives exactly one stream at a time no matter how many are live;
   *  `null` receives none ("Sair da live") until the viewer picks one again.
   *  `preview` says a presenter opened their own broadcast on purpose: its picture
   *  then keeps flowing for them (see audience-changed). */
  | { kind: "select-stream"; slot: number | null; preview?: boolean }
  /**
   * Client -> server: which simulcast version this viewer wants. "auto" lets the relay
   * pick from what the viewer's connection keeps up with (see server/src/ws/autoLayer.ts).
   */
  | { kind: "select-layer"; layer: number | "auto" }
  /** Server -> client: the version now being sent, and whether "auto" chose it. */
  | { kind: "layer-changed"; layer: number; auto: boolean }
  /**
   * Plays an attention chime in a presenter's capture tab -- for reaching someone who is
   * heads-down in a game with headphones on. Admin-only, same rule as ending a
   * broadcast.
   *
   * With `slot` it's the admin asking; the server then relays it without one to that
   * slot's presenter, mirroring how request-stop-presenting works.
   */
  | { kind: "play-alert"; slot?: number; sound?: AlertSound }
  /**
   * The broadcast list: this channel's broadcasts for everyone, every broadcast on the
   * relay (other Discord servers included) for an admin. Polled by the client while the
   * list is open rather than pushed, so the server doesn't have to track which sockets
   * have a panel showing.
   */
  | { kind: "request-active-broadcasts" }
  | { kind: "active-broadcasts"; broadcasts: ActiveBroadcast[] }
  | { kind: "viewer-count"; count: number }
  /** Who is in this room (the viewer list). Polled while the list is open, like the
   *  broadcast list, rather than pushed on every join and leave. */
  | { kind: "request-viewers" }
  | { kind: "viewers"; viewers: RoomViewer[] }
  /**
   * Server -> presenter: how many other people receive this broadcast (`watchers`), and
   * how many viewers want its picture (`videoWatchers`, which also counts the presenter's
   * own preview when they opened it on purpose). With no watchers the presenter stops
   * sending audio, and with no video watchers it stops the video -- upload nobody would
   * hear or see. Sent on start and whenever either number changes.
   *
   * `shownWatchers` and `shownVideoWatchers` are the same counts without admins watching
   * hidden (set-hidden): what the presenter's UI shows. Sending follows the real ones.
   */
  | {
      kind: "audience-changed";
      watchers: number;
      videoWatchers: number;
      shownWatchers: number;
      shownVideoWatchers: number;
    }
  /**
   * Server -> a simulcast presenter: the layers some viewer receives right now. The
   * others are paused, so a broadcast whose viewers all sit on one version doesn't spend
   * upload and an encoder on the rest. Sent on start and whenever the set changes.
   */
  | { kind: "layers-in-use"; layers: number[] }
  /**
   * Viewer -> server: frames are arriving later and later (measured against their own
   * capture timestamps), or this machine can't decode them in time. The relay can't see
   * it itself behind a proxy that buffers for it, so "auto" steps down on this signal.
   */
  | { kind: "report-congestion" }
  /**
   * Presenter -> server, answered at once with uplink-probe-ack: a probe sent behind the
   * frames already queued on the presenter's upload, so its round trip shows how long
   * that queue is. A queue in the home router is what raises the presenter's ping in a
   * game while live, long before the browser's own send buffer fills.
   */
  | { kind: "uplink-probe"; id: number }
  | { kind: "uplink-probe-ack"; id: number }
  /**
   * Admin -> server: play the broadcast on `slot` this much louder for everyone (a quiet
   * presenter). The relay checks the admin itself, stores it on the broadcast and sends
   * the new stream list, so late joiners get it too. 1 is as sent; see StreamInfo.gain.
   */
  | { kind: "set-stream-gain"; slot: number; gain: number }
  /**
   * Viewer -> server: the apps this viewer doesn't want to hear, by exe name; only their
   * own sound changes (AudioVariant). Kept across broadcasts; empty hears everything.
   */
  | { kind: "set-muted-apps"; exes: string[] }
  /** Server -> presenter: the mixes viewers need now, besides variant 0. */
  | { kind: "audio-variants"; variants: AudioVariant[] }
  /** Presenter -> server: the apps in its sound now, for StreamInfo.audioApps. */
  | { kind: "presenter-audio-apps"; apps: string[] }
  /** Desktop presenter -> server: which apps its per-app audio is capturing (AppAudioStatus). */
  | { kind: "presenter-audio-status"; status: AppAudioStatus }
  /**
   * Server -> an admin watching `slot`: that presenter's capture status, so "no game
   * sound" can be diagnosed without touching their PC. Null when it never sent one.
   */
  | { kind: "audio-status"; slot: number; status: AppAudioStatus | null }
  /**
   * Admin -> server (with `slot`), then server -> that slot's presenter (without): take
   * one app (by exe name) out of the live's per-app audio, or put it back. Only admins
   * can; the presenter isn't told and can't undo it -- it lasts until that live ends.
   */
  | { kind: "set-app-audio-disabled"; slot?: number; exe: string; disabled: boolean }
  /** Viewer -> server, and server -> presenter; `layer` (to the presenter) names the encoder. */
  | { kind: "request-keyframe"; layer?: number }
  /**
   * Server -> the *other* connection when the same user (matched by userId) joins the
   * room again from a second tab (e.g. opens "assistir numa aba do navegador" while the
   * Activity is still open). Video/audio stop flowing to the paused connection so the
   * same stream isn't sent twice to the same person -- each extra copy is a full extra
   * viewer's worth of egress for zero benefit, since nobody is watching it.
   */
  | { kind: "viewing-paused" }
  /** Server -> a paused connection once frames resume flowing to it again. */
  | { kind: "viewing-resumed" }
  /** Client -> server: explicitly resume a paused connection (e.g. "Retomar aqui" in
   *  the Activity) without waiting for the other tab to disconnect. */
  | { kind: "resume-viewing" }
  /**
   * Client -> server: this viewer wants (or no longer wants) video frames -- audio
   * keeps flowing either way. For someone who only wants to listen along (e.g. music)
   * without watching, this saves the video share of their egress for as long as it's
   * off, unlike pausing the whole connection.
   */
  | { kind: "set-video-enabled"; enabled: boolean }
  /**
   * Presenter -> server: "Dar controle" on someone in the viewer list. They get control
   * at once, and whoever had it loses it.
   */
  | { kind: "grant-remote-control"; userId: string }
  /**
   * Admin viewer -> server: take control of the live they watch, without the presenter
   * handing it over (the presenter often can't find "Dar controle"). The server checks the
   * sender is an admin; the presenter is told with `admin: true` so it accepts it.
   */
  | { kind: "take-remote-control" }
  /** Presenter ("Tomar de volta") or viewer ("Soltar controle") -> server. */
  | { kind: "release-remote-control" }
  /** Server -> the presenter and the viewer handed control. */
  | {
      kind: "remote-control-state";
      slot: number;
      state: RemoteControlStateName;
      userId: string;
      name?: string | null;
      reason?: RemoteControlEndReason;
      /** An admin took control themselves: the presenter accepts without a local grant. */
      admin?: boolean;
    }
  /** Viewer -> server -> presenter, forwarded only from the allowed connection. */
  | { kind: "remote-input"; event: RemoteInputEvent }
  | { kind: "room-full" }
  /** `code` is set when the client should react, not just show the text. */
  | { kind: "error"; message: string; code?: "invalid-session" };

const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder();

export function encodeControlMessage(slot: number, message: ControlMessage): Uint8Array {
  const payload = textEncoder.encode(JSON.stringify(message));
  return encodeFrame({ slot, type: FrameType.Control, timestamp: Date.now(), clock: 0 }, payload);
}

export function decodeControlMessage(frame: EncodedFrame): ControlMessage {
  return JSON.parse(textDecoder.decode(frame.payload)) as ControlMessage;
}
