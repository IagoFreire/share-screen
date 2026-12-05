import type { ActiveBroadcast, StoredLogin } from "@screenshare-bot/shared";
import { avatar, h, icon } from "../desktop/dom.js";
import { mountWatchView, type WatchView } from "../watchView.js";
import { ICON_BACK, ICON_EYE, ICON_LIVES } from "./icons.js";

/** The lives from every server the user belongs to, and the player for one of them. */

const REFRESH_INTERVAL_MS = 5000;
/** Both bars (back on top, controls below) fade after this long without a touch. */
const BAR_IDLE_MS = 4000;
/** A tap on one of these uses the control; anywhere else on the video shows or hides the bars. */
const CONTROL_SELECTOR = "button, input, a, select, .broadcasts-panel, [class*='-pop']";

type LockableOrientation = ScreenOrientation & { lock?(orientation: string): Promise<void>; unlock?(): void };

/**
 * Landscape for the player. Android lets a page go fullscreen and lock the rotation.
 * iPhone allows neither: there the video stays centred while the phone is upright and
 * fills the screen once the phone turns (if its rotation lock is off).
 */
async function enterLandscape(stage: HTMLElement): Promise<void> {
  try {
    if (stage.requestFullscreen && !document.fullscreenElement) await stage.requestFullscreen({ navigationUI: "hide" });
    await (screen.orientation as LockableOrientation | undefined)?.lock?.("landscape");
  } catch {
    // Not supported (iPhone, desktop): the page follows the phone's own rotation.
  }
}

function exitLandscape(): void {
  try {
    (screen.orientation as LockableOrientation | undefined)?.unlock?.();
  } catch {
    // Nothing was locked.
  }
  if (document.fullscreenElement) void document.exitFullscreen().catch(() => undefined);
}

export interface LivesTab {
  element: HTMLElement;
  /** Starts or stops the list refresh and, when leaving the tab, the player. */
  setActive(active: boolean): void;
}

function viewers(count: number): HTMLElement {
  return h("span", { class: "m-viewers" }, icon(ICON_EYE, "m-viewers-icon"), String(count));
}

export function createLivesTab(login: StoredLogin, onSessionInvalid: () => void): LivesTab {
  let timer: ReturnType<typeof setInterval> | null = null;
  let view: WatchView | null = null;
  let listKey = "";
  const list = h("div", {}, h("p", { class: "m-status" }, "Carregando lives…"));
  const stageHead = h("div", { class: "m-theater-bar" });
  const playerHost = h("div", { class: "m-player" });
  const playerStatus = h("p", { class: "m-theater-status" });
  const stage = h("div", { class: "m-theater" }, playerHost, stageHead, playerStatus);
  stage.hidden = true;
  let idleTimer: ReturnType<typeof setTimeout> | undefined;

  function wake(): void {
    stage.classList.remove("is-idle");
    clearTimeout(idleTimer);
    idleTimer = setTimeout(() => stage.classList.add("is-idle"), BAR_IDLE_MS);
  }

  function hideBars(): void {
    clearTimeout(idleTimer);
    stage.classList.add("is-idle");
  }

  // A tap on the video shows both bars, or hides them if they are up; using a control
  // keeps them up a little longer.
  stage.addEventListener("click", (event) => {
    const onControl = event.target instanceof Element && event.target.closest(CONTROL_SELECTOR) !== null;
    if (onControl || stage.classList.contains("is-idle")) wake();
    else hideBars();
  });
  // Android's back gesture leaves fullscreen first: treat it as "Voltar".
  document.addEventListener("fullscreenchange", () => {
    if (!document.fullscreenElement && !stage.hidden) closePlayer();
  });
  const element = h("section", {}, list, stage);

  function closePlayer(): void {
    view?.destroy();
    view = null;
    playerHost.replaceChildren();
    stage.hidden = true;
    list.hidden = false;
    clearTimeout(idleTimer);
    document.body.classList.remove("no-scroll");
    exitLandscape();
  }

  function watch(broadcast: ActiveBroadcast): void {
    view?.destroy();
    view = null;
    list.hidden = true;
    stage.hidden = false;
    document.body.classList.add("no-scroll");
    // Still inside the tap, which fullscreen and the orientation lock both require.
    void enterLandscape(stage);
    wake();
    playerStatus.textContent = "";
    const presenter = broadcast.presenterName ?? "Alguém";
    stageHead.replaceChildren(
      h(
        "button",
        { class: "m-theater-back", type: "button", "aria-label": "Voltar para a lista de lives", onClick: () => closePlayer() },
        icon(ICON_BACK, "m-tab-glyph"),
        "Voltar",
      ),
      h(
        "div",
        { class: "m-card-text" },
        h("strong", {}, presenter),
        h("span", {}, `${broadcast.guildName ?? "Servidor"} · ${broadcast.channelName ?? "canal"}`),
      ),
      h("span", { class: "m-badge" }, "AO VIVO"),
    );
    let picked = false;
    const protocol = window.location.protocol === "https:" ? "wss" : "ws";
    view = mountWatchView({
      root: playerHost,
      wsUrl: `${protocol}://${window.location.host}/ws`,
      roomId: broadcast.roomId,
      userId: login.user.id,
      guildId: broadcast.guildId,
      session: login.session,
      embedded: true,
      onStatus: (text) => (playerStatus.textContent = text),
      onSessionInvalid,
      onJoined: () => {
        // The relay picks the first live in the room; switch to the one tapped, once.
        if (picked) return;
        picked = true;
        void view?.openBroadcast(broadcast);
      },
    });
  }

  function liveCard(broadcast: ActiveBroadcast): HTMLElement {
    const presenter = broadcast.presenterName ?? "Alguém";
    return h(
      "button",
      { class: "m-card", type: "button", onClick: () => watch(broadcast) },
      h("span", { class: "m-live-avatar" }, avatar(presenter, null, broadcast.presenterId ?? presenter, "m-avatar")),
      h("span", { class: "m-card-text" }, h("strong", {}, presenter), h("span", {}, `# ${broadcast.channelName ?? "canal"}`)),
      h("span", { class: "m-live-side" }, h("span", { class: "m-badge" }, "AO VIVO"), viewers(broadcast.viewerCount)),
    );
  }

  function render(broadcasts: ActiveBroadcast[]): void {
    const key = JSON.stringify(broadcasts);
    if (key === listKey) return;
    listKey = key;
    if (!broadcasts.length) {
      list.replaceChildren(
        h(
          "div",
          { class: "m-empty" },
          icon(ICON_LIVES, "m-empty-icon"),
          h("strong", {}, "Ninguém ao vivo agora"),
          h("span", {}, "Quando alguém transmitir num servidor seu, aparece aqui."),
        ),
      );
      return;
    }
    const byServer = new Map<string, ActiveBroadcast[]>();
    for (const broadcast of broadcasts) {
      const server = broadcast.guildName ?? "Servidor";
      byServer.set(server, [...(byServer.get(server) ?? []), broadcast]);
    }
    list.replaceChildren(
      ...[...byServer].flatMap(([server, lives]) => [h("h2", { class: "m-section-title" }, server), ...lives.map(liveCard)]),
    );
  }

  async function refresh(): Promise<void> {
    try {
      const response = await fetch("/api/mobile/lives", { headers: { Authorization: `Bearer ${login.session}` } });
      if (response.status === 401) return onSessionInvalid();
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      render(((await response.json()) as { broadcasts: ActiveBroadcast[] }).broadcasts);
    } catch {
      listKey = "";
      list.replaceChildren(h("p", { class: "m-status" }, "Não deu para buscar as lives. Tentando de novo…"));
    }
  }

  return {
    element,
    setActive(active) {
      if (timer) clearInterval(timer);
      timer = null;
      if (!active) return closePlayer();
      void refresh();
      timer = setInterval(() => void refresh(), REFRESH_INTERVAL_MS);
    },
  };
}
