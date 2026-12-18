import type { ActiveBroadcast, AudioParams, ControlMessage, StreamInfo } from "@screenshare-bot/shared";
import { WsClient } from "../net/wsClient.js";
import { startAudioDecodePipeline, type AudioDecodePipeline } from "../playback/audioDecodePipeline.js";
import { createMediaClock } from "../playback/mediaClock.js";
import { createStreamReceiver } from "../playback/streamReceiver.js";
import { startVideoDecodePipeline, type VideoDecodePipeline } from "../playback/videoDecodePipeline.js";
import { ICON_MUTED, ICON_VOLUME } from "./icons.js";

/**
 * Lives watched next to the main one ("+" in the broadcast list): each tile is a
 * connection of its own to that live's room, which plays only that live -- picture and
 * sound, muted on its own -- and closes when it ends. The relay already lets one person
 * hold several connections: a join with `watchNothing` pauses none of the others, and a
 * pause the main connection causes on reconnect is undone with "resume-viewing".
 */

export interface ExtraLivesOptions {
  /** Where the tiles go: the player, which positions them (see App.ts). */
  host: HTMLElement;
  wsUrl: string;
  userId: string;
  /** A tile opened or closed: the host lays the grid out again. */
  onChange: () => void;
}

export interface ExtraLive {
  readonly roomId: string;
  readonly slot: number;
  readonly element: HTMLDivElement;
}

export interface ExtraLives {
  open: (broadcast: ActiveBroadcast) => void;
  has: (roomId: string, slot: number) => boolean;
  list: () => readonly ExtraLive[];
  closeAll: () => void;
}

const CLOSE_GLYPH = "&times;";

export function createExtraLives(options: ExtraLivesOptions): ExtraLives {
  const tiles: Tile[] = [];

  function remove(tile: Tile): void {
    const index = tiles.indexOf(tile);
    if (index < 0) return;
    tiles.splice(index, 1);
    tile.stop();
    options.onChange();
  }

  return {
    open(broadcast) {
      if (tiles.some((tile) => tile.roomId === broadcast.roomId && tile.slot === broadcast.slot)) return;
      const tile = createTile(broadcast, options, () => remove(tile));
      tiles.push(tile);
      options.host.append(tile.element);
      options.onChange();
    },
    has: (roomId, slot) => tiles.some((tile) => tile.roomId === roomId && tile.slot === slot),
    list: () => tiles,
    closeAll() {
      for (const tile of [...tiles]) remove(tile);
    },
  };
}

interface Tile extends ExtraLive {
  stop: () => void;
}

function createTile(broadcast: ActiveBroadcast, options: ExtraLivesOptions, close: () => void): Tile {
  const { roomId, slot } = broadcast;
  const isOwn = options.userId !== "" && broadcast.presenterId === options.userId;

  const element = document.createElement("div");
  element.className = "extra-live";
  element.innerHTML = `
    <canvas class="extra-live-canvas"></canvas>
    <p class="extra-live-message">Carregando a live…</p>
    <span class="extra-live-tag"></span>
    <div class="extra-live-actions">
      <button class="icon-btn extra-live-mute" type="button" title="Mudo">${ICON_VOLUME}</button>
      <button class="icon-btn extra-live-close" type="button" title="Fechar esta live">${CLOSE_GLYPH}</button>
    </div>
  `;
  const canvas = element.querySelector<HTMLCanvasElement>(".extra-live-canvas")!;
  const message = element.querySelector<HTMLParagraphElement>(".extra-live-message")!;
  const muteButton = element.querySelector<HTMLButtonElement>(".extra-live-mute")!;
  element.querySelector<HTMLSpanElement>(".extra-live-tag")!.textContent =
    broadcast.presenterName || "Transmissão";

  const clock = createMediaClock();
  let video: VideoDecodePipeline | null = null;
  let audio: AudioDecodePipeline | null = null;
  let audioParams: AudioParams | null = null;
  let muted = false;
  let stopped = false;
  let videoGeneration = 0;

  const receiver = createStreamReceiver({
    requestKeyframe: () => socket.sendControl({ kind: "request-keyframe" }),
    reportCongestion: () => socket.sendControl({ kind: "report-congestion" }),
  });

  function syncMuteButton(): void {
    muteButton.innerHTML = muted ? ICON_MUTED : ICON_VOLUME;
    muteButton.classList.toggle("is-off", muted);
    muteButton.disabled = isOwn;
    audio?.setVolume(muted ? 0 : 1);
  }

  function setAudio(stream: StreamInfo): void {
    // Your own live never plays its sound back to you (see App.ts's ensureAudioPipeline).
    const params = isOwn ? null : (stream.audio ?? null);
    const same =
      params && audioParams && params.sampleRate === audioParams.sampleRate && params.channels === audioParams.channels;
    if (!same) {
      audio?.stop();
      audio = null;
      audioParams = params;
      if (params) audio = startAudioDecodePipeline(params, clock);
    }
    audio?.setStreamGain(stream.gain ?? 1);
    syncMuteButton();
  }

  async function startVideo(): Promise<void> {
    if (video) return;
    const generation = ++videoGeneration;
    const pipeline = await startVideoDecodePipeline(canvas, {
      clock,
      onKeyframeNeeded: () => socket.sendControl({ kind: "request-keyframe" }),
      onOverload: () => receiver.reportCongestion(),
      onFirstFrame: () => {
        message.hidden = true;
      },
    });
    if (stopped || generation !== videoGeneration) {
      pipeline.stop();
      return;
    }
    video = pipeline;
  }

  function onControl(control: ControlMessage): void {
    switch (control.kind) {
      case "joined": {
        const stream = control.streams.find((s) => s.slot === slot);
        if (!stream) {
          close();
          return;
        }
        setAudio(stream);
        // The decoder first, so the keyframe asked for below has somewhere to land.
        void startVideo().then(() => {
          if (stopped) return;
          socket.sendControl({ kind: "select-stream", slot, ...(isOwn ? { preview: true } : {}) });
          socket.sendControl({ kind: "request-keyframe" });
        });
        return;
      }
      case "streams-changed": {
        const stream = control.streams.find((s) => s.slot === slot);
        // The live ended: the relay moved this connection to another one, which this
        // tile never shows.
        if (!stream) {
          close();
          return;
        }
        setAudio(stream);
        return;
      }
      // The same person's main connection (re)joined and paused this one; it keeps going.
      case "viewing-paused":
        socket.sendControl({ kind: "resume-viewing" });
        return;
      case "room-full":
      case "error":
        close();
        return;
      default:
        return;
    }
  }

  const socket = new WsClient(options.wsUrl, {
    onOpen: () =>
      socket.sendControl({
        kind: "join",
        roomId,
        userId: options.userId,
        guildId: broadcast.guildId,
        watchNothing: true,
      }),
    onClose: () => {},
    onControl,
    onFrame: (frame) => receiver.route(frame, { slot, video, audio }),
  });

  muteButton.addEventListener("click", () => {
    muted = !muted;
    syncMuteButton();
  });
  element.querySelector<HTMLButtonElement>(".extra-live-close")!.addEventListener("click", close);
  syncMuteButton();
  socket.connect();

  return {
    roomId,
    slot,
    element,
    stop() {
      stopped = true;
      videoGeneration++;
      socket.close();
      video?.stop();
      video = null;
      audio?.stop();
      audio = null;
      element.remove();
    },
  };
}
