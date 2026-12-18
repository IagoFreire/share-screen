import { describe, expect, it } from "vitest";
import { MAX_AUDIO_VARIANTS } from "@screenshare-bot/shared";
import { effectiveMuted, planVariants, sanitizeAudioApps, sanitizeMutedApps, variantFor } from "./audioVariants.js";

describe("per-viewer audio variants", () => {
  it("keeps only valid exe names, lower case, sorted, once", () => {
    expect(sanitizeMutedApps(["Spotify.exe", "spotify.exe", "C:\\x.exe", 3, "chrome.exe"])).toEqual([
      "chrome.exe",
      "spotify.exe",
    ]);
    expect(sanitizeMutedApps("spotify.exe")).toBeNull();
  });

  it("keeps the presenter's spelling of its apps, once each", () => {
    expect(sanitizeAudioApps(["Spotify.exe", "chrome.exe", "spotify.exe", "../x"])).toEqual(["chrome.exe", "Spotify.exe"]);
  });

  it("ignores muted apps the broadcast doesn't have", () => {
    expect(effectiveMuted(["chrome.exe", "spotify.exe"], ["Spotify.exe", "game.exe"])).toEqual(["spotify.exe"]);
  });

  it("makes one variant per distinct set and none for hearing everything", () => {
    const variants = planVariants([], [["spotify.exe"], [], ["spotify.exe"], ["chrome.exe", "spotify.exe"]]);
    expect(variants).toEqual([
      { id: 1, muted: ["spotify.exe"] },
      { id: 2, muted: ["chrome.exe", "spotify.exe"] },
    ]);
    expect(variantFor(variants, ["chrome.exe", "spotify.exe"])).toBe(2);
    expect(variantFor(variants, [])).toBe(0);
  });

  it("keeps a variant's id while someone still uses it", () => {
    const first = planVariants([], [["a.exe"], ["b.exe"]]);
    const next = planVariants(first, [["b.exe"], ["c.exe"]]);
    expect(next).toEqual([
      { id: 1, muted: ["c.exe"] },
      { id: 2, muted: ["b.exe"] },
    ]);
  });

  it("past the limit, the extra viewers hear every app", () => {
    const wanted = Array.from({ length: MAX_AUDIO_VARIANTS + 2 }, (_, i) => [`app${i}.exe`]);
    const variants = planVariants([], wanted);
    expect(variants).toHaveLength(MAX_AUDIO_VARIANTS);
    expect(variantFor(variants, [`app${MAX_AUDIO_VARIANTS + 1}.exe`])).toBe(0);
  });
});
