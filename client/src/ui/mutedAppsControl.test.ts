import { describe, expect, it } from "vitest";
import { createMutedApps, mutedAppRows, mutedAppsButtonLabel, normalizeMuted } from "./mutedAppsControl.js";

function memoryStorage(initial: Record<string, string> = {}) {
  const data = new Map(Object.entries(initial));
  return {
    getItem: (key: string) => data.get(key) ?? null,
    setItem: (key: string, value: string) => void data.set(key, value),
    data,
  };
}

describe("muting apps for yourself", () => {
  it("keeps valid exe names only, lower case, once, sorted", () => {
    expect(normalizeMuted(["Spotify.exe", "spotify.exe", "x", "C:/a.exe", "chrome.exe"])).toEqual([
      "chrome.exe",
      "spotify.exe",
    ]);
    expect(normalizeMuted("spotify.exe")).toEqual([]);
  });

  it("remembers the choice on this device", () => {
    const storage = memoryStorage();
    const muted = createMutedApps(storage);
    expect(muted.set("Spotify.exe", true)).toEqual(["spotify.exe"]);
    expect(createMutedApps(storage).list()).toEqual(["spotify.exe"]);
    expect(muted.set("spotify.exe", false)).toEqual([]);
    expect(createMutedApps(storage).list()).toEqual([]);
  });

  it("starts hearing everything when storage is broken or missing", () => {
    expect(createMutedApps(memoryStorage({ "screenshare-bot:muted-apps": "{oops" })).list()).toEqual([]);
    const muted = createMutedApps(null);
    expect(muted.set("game.exe", true)).toEqual(["game.exe"]);
  });

  it("shows the live's apps with what this viewer muted", () => {
    const rows = mutedAppRows(["Spotify.exe", "chrome.exe"], ["spotify.exe"]);
    expect(rows).toEqual([
      { exe: "chrome.exe", name: "chrome", muted: false },
      { exe: "Spotify.exe", name: "Spotify", muted: true },
    ]);
    expect(mutedAppsButtonLabel(rows)).toBe("Sons · 1 mudo");
    expect(mutedAppsButtonLabel(mutedAppRows(["a.exe"], []))).toBe("Sons");
  });
});
