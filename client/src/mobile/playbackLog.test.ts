import { expect, it } from "vitest";
import { FrameType } from "@screenshare-bot/shared";
import { createPlaybackLog } from "./playbackLog.js";

const stats = {
  audio: null, video: null, receiver: { queueDelayMs: null, gaps: 0, congestionReports: 0 },
  layer: 1, autoLayer: false,
};
const frame = { slot: 1, timestamp: 0, clock: 0, payload: new Uint8Array(123) };

it("records a two-second interruption and the keyframe without retaining content", () => {
  let time = 0;
  const log = createPlaybackLog(() => time);
  log.arrival({ ...frame, type: FrameType.Audio });
  log.arrival({ ...frame, type: FrameType.Video });
  time = 1500;
  expect(log.sample(stats).audio.ageMs).toBe(1500);
  time = 2000;
  log.arrival({ ...frame, type: FrameType.Video, keyFrame: true });
  log.arrival({ ...frame, type: FrameType.Audio });
  const entry = log.sample(stats);
  expect(entry.audio.gapMs).toBe(2000);
  expect(entry.video.gapMs).toBe(2000);
  expect(entry.keys).toEqual([{ ms: 2000, bytes: 123 }]);
  expect(log.sample(stats).keys).toEqual([]);
  expect(log.exportJson()).not.toContain("payload");
});

it("limits history to one minute even across suspension", () => {
  let time = 0;
  const log = createPlaybackLog(() => time);
  for (; time <= 120000; time += 500) log.sample(stats);
  expect(JSON.parse(log.exportJson())).toHaveLength(120);
  time += 70000;
  log.sample(stats);
  expect(JSON.parse(log.exportJson())).toHaveLength(1);
});
