import type { AppAudioStatus, DesktopUser } from "./protocol.js";

/**
 * The bridge the desktop app's preload exposes as `window.desktop` to desktop.html.
 * Lives in shared/ because both ends need it: the Electron preload implements it, the
 * page (served by the relay like any other client page) consumes it.
 */

/** A screen or window the user can broadcast, as the picker shows it. */
export interface DesktopSource {
  id: string;
  name: string;
  kind: "screen" | "window";
  thumbnailDataUrl: string;
  iconDataUrl: string | null;
}

/** An app currently playing sound, for the "Áudio da live" list. */
export interface AudioApp {
  /** Executable name, e.g. "Discord.exe" -- what exclusions are keyed by. */
  exe: string;
  name: string;
  /** Current level, 0..1, for the meter. */
  peak: number;
}

/** Per-app audio: Windows process loopback through the bundled audio helper. */
export interface DesktopAppAudio {
  listApps(): Promise<AudioApp[]>;
  /** Starts the mix of every app except `exclude` (and the ScreenShare app itself). */
  start(exclude: string[]): Promise<void>;
  stop(): void;
  /** 10 ms blocks of 48 kHz stereo interleaved float32. Returns an unsubscribe function. */
  onBlock(listener: (pcm: Float32Array) => void): () => void;
  /** The helper died mid-live. */
  onEnded(listener: () => void): void;
  /**
   * Which apps the helper captures, whenever that changes. Optional: apps before 0.7.0
   * don't have it. Returns an unsubscribe function.
   */
  onStatus?(listener: (status: AppAudioStatus) => void): () => void;
  /**
   * Replaces the apps an admin took out of the running mix (set-app-audio-disabled).
   * Optional: apps before this existed don't have it.
   */
  setDisabled?(exes: string[]): void;
}

/** Where the app's own update stands (electron-updater, from the GitHub Releases). */
export type UpdateStatus =
  | { state: "idle" }
  | { state: "checking" }
  | { state: "up-to-date" }
  | { state: "downloading"; version: string; percent: number }
  | { state: "ready"; version: string }
  /** A dev run has no release feed to update from. */
  | { state: "unsupported" }
  | { state: "error"; message: string };

export interface DesktopUpdates {
  /** The installed version, and the update's state right now. */
  getState(): Promise<{ version: string; status: UpdateStatus }>;
  /** Looks for a newer release; one found downloads by itself. Progress comes through onStatus. */
  check(): Promise<void>;
  /** Restarts into the downloaded update (ending a live first). */
  install(): void;
  onStatus(listener: (status: UpdateStatus) => void): void;
}

/** What the app remembers between launches after "Entrar com Discord". */
export interface StoredLogin {
  session: string;
  user: DesktopUser;
}

export interface DesktopApi {
  getSources(): Promise<DesktopSource[]>;
  /** Applies to the NEXT getDisplayMedia() call only. `audio: false` makes a silent live. */
  selectSource(id: string, options?: { audio: boolean }): Promise<void>;
  /** Rejects with an Error whose message is ready to show (pt-BR). */
  login(): Promise<StoredLogin>;
  /** Gives up on a login still waiting for the browser; the pending login() rejects. */
  cancelLogin(): Promise<void>;
  /**
   * Logs in with a 6-digit code from the Activity, the phone or another Janja instead
   * of Discord. Rejects with a pt-BR message. Missing on apps before 0.15.0.
   */
  loginWithCode?(code: string): Promise<StoredLogin>;
  getStoredLogin(): Promise<StoredLogin | null>;
  logout(): Promise<void>;
  /** Tells the tray whether a broadcast is live. */
  setLive(live: boolean): void;
  /** A Windows notification, for when the window is hidden or minimized. */
  notify(title: string, body: string): void;
  /**
   * Windows' own device connected/disconnected sound (for the alert button), or null
   * when this PC doesn't have it. Missing before 0.11.0.
   */
  alertSound?(sound: "usb-in" | "usb-out"): Promise<Uint8Array | null>;
  /** Brings the window up from the tray or behind other windows. Missing before 0.9.0. */
  focusWindow?(): void;
  /**
   * A janja:// link (the Activity's "Compartilhar tela", via present.html) asked to go
   * live in this relay room -- including the one that launched the app. Returns the
   * unsubscribe. Missing before 0.9.0.
   */
  onOpenTransmitRequested?(listener: (target: { roomId: string; guildId: string | null }) => void): () => void;
  /** The tray's "Encerrar transmissão" was clicked. */
  onEndLiveRequested(listener: () => void): void;
  appAudio: DesktopAppAudio;
  /** Missing before 0.6.0, whose preload predates it. */
  updates?: DesktopUpdates;
  windowControls: {
    minimize(): void;
    toggleMaximize(): void;
    close(): void;
  };
}

declare global {
  interface Window {
    desktop?: DesktopApi;
  }
}
