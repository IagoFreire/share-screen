import type { AudioVariant } from "@screenshare-bot/shared";
import { isAppExeName, MAX_AUDIO_APPS, MAX_AUDIO_VARIANTS, MAX_MUTED_APPS } from "@screenshare-bot/shared";

/**
 * Per-viewer app muting (see AudioVariant in the shared protocol): which mixes a
 * presenter has to make, and which one each viewer gets. Pure, so the relay only wires it.
 */

/** A list of exe names from a client: valid ones only, lower case, no repeats, sorted. */
export function sanitizeExeList(value: unknown, max: number): string[] | null {
  if (!Array.isArray(value)) return null;
  const names = value.filter(isAppExeName).map((exe) => exe.toLowerCase());
  return [...new Set(names)].sort().slice(0, max);
}

export function sanitizeMutedApps(value: unknown): string[] | null {
  return sanitizeExeList(value, MAX_MUTED_APPS);
}

/** A presenter's app list: valid names as it spells them (shown to viewers), once each, sorted. */
export function sanitizeAudioApps(value: unknown): string[] | null {
  if (!Array.isArray(value)) return null;
  const byName = new Map<string, string>();
  for (const exe of value.filter(isAppExeName)) {
    if (!byName.has(exe.toLowerCase())) byName.set(exe.toLowerCase(), exe);
  }
  return [...byName.entries()]
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([, exe]) => exe)
    .slice(0, MAX_AUDIO_APPS);
}

/** What a viewer mutes that this broadcast actually has: muting an absent app changes nothing. */
export function effectiveMuted(muted: readonly string[], audioApps: readonly string[]): string[] {
  const present = new Set(audioApps.map((exe) => exe.toLowerCase()));
  return muted.filter((exe) => present.has(exe));
}

function key(muted: readonly string[]): string {
  return muted.join(",");
}

/**
 * The variants needed for these viewers' sets: a set already in `previous` keeps its id
 * (the presenter's encoder for it keeps running), a new one takes the lowest free id.
 * Sets past MAX_AUDIO_VARIANTS get none -- those viewers hear every app -- and the
 * empty set never needs one (it is variant 0).
 */
export function planVariants(previous: readonly AudioVariant[], wanted: ReadonlyArray<readonly string[]>): AudioVariant[] {
  const sets = new Map<string, string[]>();
  for (const muted of wanted) {
    if (muted.length > 0) sets.set(key(muted), [...muted]);
  }
  const kept = previous.filter((variant) => sets.has(key(variant.muted)));
  const used = new Set(kept.map((variant) => variant.id));
  const fresh: AudioVariant[] = [];
  for (const [setKey, muted] of sets) {
    if (kept.some((variant) => key(variant.muted) === setKey)) continue;
    let id = 1;
    while (used.has(id)) id += 1;
    if (id > MAX_AUDIO_VARIANTS) break;
    used.add(id);
    fresh.push({ id, muted });
  }
  return [...kept, ...fresh].sort((a, b) => a.id - b.id);
}

export function sameVariants(a: readonly AudioVariant[], b: readonly AudioVariant[]): boolean {
  return a.length === b.length && a.every((variant, i) => variant.id === b[i].id && key(variant.muted) === key(b[i].muted));
}

/** The variant whose frames a viewer with this effective set receives; 0 is every app. */
export function variantFor(variants: readonly AudioVariant[], muted: readonly string[]): number {
  if (muted.length === 0) return 0;
  return variants.find((variant) => key(variant.muted) === key(muted))?.id ?? 0;
}
