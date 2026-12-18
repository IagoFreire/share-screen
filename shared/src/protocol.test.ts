import { describe, expect, it } from "vitest";
import { buildQualityPreset, planLayers, POTATO_PRESET } from "./constants.js";
import { decodeFrame, encodeFrame, FrameType, isAlertSound } from "./protocol.js";

describe("frame encoding", () => {
  it("encodeFrame/decodeFrame round-trips header and payload", () => {
    const encoded = encodeFrame(
      { slot: 2, type: FrameType.Video, timestamp: 1234.5, clock: 7, keyFrame: true },
      new Uint8Array([1, 2, 3]),
    );

    const decoded = decodeFrame(encoded);

    expect(decoded.slot).toBe(2);
    expect(decoded.type).toBe(FrameType.Video);
    expect(decoded.timestamp).toBe(1234.5);
    expect(decoded.clock).toBe(7);
    expect(decoded.keyFrame).toBe(true);
    expect(Array.from(decoded.payload)).toEqual([1, 2, 3]);
  });

  it("carries the simulcast layer alongside the keyframe flag", () => {
    const encoded = encodeFrame(
      { slot: 1, type: FrameType.Video, timestamp: 1, clock: 1, keyFrame: true, layer: 2 },
      new Uint8Array([0]),
    );

    const decoded = decodeFrame(encoded);

    expect(decoded.layer).toBe(2);
    expect(decoded.keyFrame).toBe(true);
  });

  it("carries an audio frame's mix variant", () => {
    const decoded = decodeFrame(
      encodeFrame({ slot: 0, type: FrameType.Audio, timestamp: 1, clock: 1, variant: 8 }, new Uint8Array([1])),
    );
    expect(decoded.variant).toBe(8);
    expect(decoded.layer).toBe(0);
    expect(decoded.keyFrame).toBe(false);
  });

  it("reads frames from single-layer senders as layer 0", () => {
    const decoded = decodeFrame(encodeFrame({ slot: 1, type: FrameType.Video, timestamp: 1, clock: 1 }, new Uint8Array([0])));
    expect(decoded.layer).toBe(0);
  });
});

describe("planLayers", () => {
  it("adds 720p30 and 480p30 under a 1080p60 top layer", () => {
    const layers = planLayers(buildQualityPreset("1080p", 60, "high"));

    expect(layers.map((layer) => `${layer.height}p${layer.framerate}`)).toEqual(["1080p60", "720p30", "480p30"]);
    expect(layers[0].bitrateKbps).toBe(buildQualityPreset("1080p", 60, "high").bitrateKbps);
    expect(layers[1].bitrateKbps).toBe(buildQualityPreset("720p", 30, "balanced").bitrateKbps);
  });

  it("only keeps layers below the top one", () => {
    expect(planLayers(buildQualityPreset("720p", 30, "balanced")).map((layer) => layer.height)).toEqual([720, 480]);
    expect(planLayers(buildQualityPreset("480p", 60, "balanced")).map((layer) => layer.height)).toEqual([480]);
  });

  it("sends the Potato preset as one 720p30 version with no lighter layers", () => {
    expect(POTATO_PRESET.height).toBe(720);
    expect(POTATO_PRESET.framerate).toBe(30);
    expect(POTATO_PRESET.bitrateKbps).toBeLessThan(buildQualityPreset("720p", 30, "balanced").bitrateKbps);
    expect(planLayers(POTATO_PRESET)).toEqual([POTATO_PRESET]);
    expect(POTATO_PRESET.lowPower).toBe(true);
    expect(buildQualityPreset("720p", 30, "balanced").lowPower).toBeUndefined();
  });
});

describe("isAlertSound", () => {
  it("accepts the sounds an alert can play", () => {
    expect(isAlertSound("knock")).toBe(true);
    expect(isAlertSound("usb-in")).toBe(true);
    expect(isAlertSound("usb-out")).toBe(true);
  });

  it("rejects anything else", () => {
    expect(isAlertSound("airhorn")).toBe(false);
    expect(isAlertSound(undefined)).toBe(false);
  });
});
