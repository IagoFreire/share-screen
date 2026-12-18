import { isAppExeName, MAX_MUTED_APPS } from "@screenshare-bot/shared";

/**
 * "Sons": muting one app of a live only for yourself (see AudioVariant in the protocol).
 * Lists the apps the watched desktop live carries (StreamInfo.audioApps); the choice is
 * kept on this device by exe name, so Spotify stays muted in the next live too, and the
 * relay hands this viewer a mix without those apps. Beside the admin's "Apps", in the
 * Activity, watch.html and the phone alike.
 */

type MutedStorage = Pick<Storage, "getItem" | "setItem">;

const KEY = "screenshare-bot:muted-apps";

/** Valid exe names, lower case, once each, sorted, at most MAX_MUTED_APPS. */
export function normalizeMuted(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  const names = value.filter(isAppExeName).map((exe) => exe.toLowerCase());
  return [...new Set(names)].sort().slice(0, MAX_MUTED_APPS);
}

export interface MutedApps {
  list(): string[];
  /** Mutes or unmutes one app; returns the new list. */
  set(exe: string, muted: boolean): string[];
}

/** Without usable storage (blocked, private window) the choice lasts until the page closes. */
export function createMutedApps(storage: MutedStorage | null): MutedApps {
  let muted: string[] = [];
  try {
    muted = normalizeMuted(JSON.parse(storage?.getItem(KEY) ?? "[]"));
  } catch {
    // Starts hearing everything.
  }
  return {
    list: () => [...muted],
    set(exe, mute) {
      const key = exe.toLowerCase();
      const others = muted.filter((name) => name !== key);
      muted = normalizeMuted(mute ? [...others, key] : others);
      try {
        storage?.setItem(KEY, JSON.stringify(muted));
      } catch {
        // Kept for this page only.
      }
      return [...muted];
    },
  };
}

export function browserMutedApps(): MutedApps {
  try {
    return createMutedApps(window.localStorage);
  } catch {
    return createMutedApps(null);
  }
}

export interface MutedAppRow {
  exe: string;
  name: string;
  muted: boolean;
}

export function mutedAppRows(apps: readonly string[], muted: readonly string[]): MutedAppRow[] {
  return apps
    .map((exe) => ({ exe, name: exe.replace(/\.exe$/i, ""), muted: muted.includes(exe.toLowerCase()) }))
    .sort((a, b) => a.name.localeCompare(b.name, "pt-BR", { sensitivity: "base" }));
}

export function mutedAppsButtonLabel(rows: readonly MutedAppRow[]): string {
  const off = rows.filter((row) => row.muted).length;
  return off > 0 ? `Sons · ${off} mudo${off > 1 ? "s" : ""}` : "Sons";
}

export interface MutedAppsControl {
  /** Goes in the player's overlay bar. */
  element: HTMLElement;
  /** `visible`: watching someone else's live that lists its apps. */
  update(state: { visible: boolean; apps: readonly string[]; muted: readonly string[] }): void;
  close(): void;
}

export function createMutedAppsControl(onToggle: (exe: string, muted: boolean) => void): MutedAppsControl {
  const element = document.createElement("div");
  element.className = "gain-control app-audio-control";
  element.style.display = "none";

  const button = document.createElement("button");
  button.type = "button";
  button.className = "gain-btn";
  button.title = "Silenciar um app desta live só pra você";
  button.setAttribute("aria-haspopup", "dialog");
  button.setAttribute("aria-expanded", "false");

  const popup = document.createElement("div");
  popup.className = "gain-pop app-audio-pop";
  popup.setAttribute("role", "dialog");
  popup.setAttribute("aria-label", "Sons desta live");
  popup.hidden = true;

  const title = document.createElement("p");
  title.className = "gain-title";
  title.textContent = "Sons desta live";
  const hint = document.createElement("p");
  hint.className = "gain-hint";
  hint.textContent = "Silenciar tira o som do app só pra você; os outros continuam ouvindo.";
  const list = document.createElement("ul");
  list.className = "app-audio-list";

  popup.append(title, hint, list);
  element.append(button, popup);

  function renderRows(rows: readonly MutedAppRow[]): void {
    const items = rows.map((row) => {
      const item = document.createElement("li");
      item.className = "app-audio-row";
      item.classList.toggle("is-off", row.muted);

      const name = document.createElement("span");
      name.className = "app-audio-name";
      name.textContent = row.name;
      name.title = row.exe;

      const toggle = document.createElement("button");
      toggle.type = "button";
      toggle.className = "app-audio-toggle";
      toggle.textContent = row.muted ? "Ouvir" : "Silenciar";
      toggle.setAttribute("aria-label", `${row.muted ? "Ouvir" : "Silenciar"} ${row.name}`);
      toggle.addEventListener("click", () => onToggle(row.exe, !row.muted));

      item.append(name, toggle);
      return item;
    });

    if (items.length === 0) {
      const empty = document.createElement("li");
      empty.className = "app-audio-empty";
      empty.textContent = "Nenhum app com som agora.";
      list.replaceChildren(empty);
    } else {
      list.replaceChildren(...items);
    }
  }

  function onOutside(event: MouseEvent): void {
    if (!element.contains(event.target as Node)) close();
  }

  function close(): void {
    popup.hidden = true;
    button.setAttribute("aria-expanded", "false");
    document.removeEventListener("click", onOutside, true);
  }

  button.addEventListener("click", () => {
    if (!popup.hidden) {
      close();
      return;
    }
    popup.hidden = false;
    button.setAttribute("aria-expanded", "true");
    document.addEventListener("click", onOutside, true);
  });

  let lastKey: string | undefined;

  return {
    element,
    update({ visible, apps, muted }) {
      element.style.display = visible ? "" : "none";
      if (!visible) {
        close();
        lastKey = undefined;
        return;
      }
      const key = `${apps.join(",")}|${muted.join(",")}`;
      if (key === lastKey) return;
      lastKey = key;
      const rows = mutedAppRows(apps, muted);
      button.textContent = mutedAppsButtonLabel(rows);
      button.classList.toggle("is-boosted", rows.some((row) => row.muted));
      renderRows(rows);
    },
    close,
  };
}
