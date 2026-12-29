import { FrameType, type EncodedFrame } from "@screenshare-bot/shared";
import type { PlaybackStatsInput } from "../ui/statsOverlay.js";

function track() {
  let last: number | null = null;
  let maxGap = 0;
  let bytes = 0;
  return {
    add(now: number, size: number) {
      if (last !== null) maxGap = Math.max(maxGap, now - last);
      last = now;
      bytes += size;
    },
    read(now: number) {
      const ageMs = last === null ? null : Math.round(now - last);
      const result = { bytes, ageMs, gapMs: Math.round(Math.max(maxGap, ageMs ?? 0)) };
      bytes = maxGap = 0;
      return result;
    },
  };
}

// Only timing, sizes and playback counters. Never retain frames, app names or login data.
export function createPlaybackLog(now = () => performance.now()) {
  const start = now();
  const audio = track();
  const video = track();
  let keys: { ms: number; bytes: number }[] = [];
  function snapshot({ audio: sound, video: picture, receiver, layer, autoLayer }: PlaybackStatsInput) {
    const at = now();
    const sample = {
      ms: Math.round(at - start), audio: audio.read(at), video: video.read(at), keys,
      sound, picture, receiver, layer, autoLayer,
    };
    keys = [];
    return sample;
  }
  const history: ReturnType<typeof snapshot>[] = [];
  return {
    arrival(frame: EncodedFrame) {
      const at = now();
      if (frame.type === FrameType.Audio) audio.add(at, frame.payload.byteLength);
      if (frame.type !== FrameType.Video) return;
      video.add(at, frame.payload.byteLength);
      if (frame.keyFrame && keys.length < 32) keys.push({ ms: Math.round(at - start), bytes: frame.payload.byteLength });
    },
    sample(stats: PlaybackStatsInput) {
      const current = snapshot(stats);
      history.push(current);
      while (history.length > 120 || history[0]!.ms <= current.ms - 60_000) history.shift();
      return current;
    },
    exportJson: () => JSON.stringify(history),
  };
}
