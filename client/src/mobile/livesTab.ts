import type { ActiveBroadcast, StoredLogin } from "@screenshare-bot/shared";
import { avatar, h, icon } from "../desktop/dom.js";
import { mountWatchView, type WatchView } from "../watchView.js";
import { ICON_BACK, ICON_EYE, ICON_LIVES } from "./icons.js";

/** The lives from every server the user belongs to, and the player for one of them. */

const REFRESH_INTERVAL_MS = 5000;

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
  const stageHead = h("div", { class: "m-stage-head" });
  const playerHost = h("div", { class: "m-player" });
  const playerStatus = h("p", { class: "m-status" });
  const stage = h("div", {}, stageHead, playerHost, playerStatus);
  stage.hidden = true;
  const element = h("section", {}, list, stage);

  function closePlayer(): void {
    view?.destroy();
    view = null;
    playerHost.replaceChildren();
    stage.hidden = true;
    list.hidden = false;
  }

  function watch(broadcast: ActiveBroadcast): void {
    closePlayer();
    list.hidden = true;
    stage.hidden = false;
    playerStatus.textContent = "";
    const presenter = broadcast.presenterName ?? "Alguém";
    stageHead.replaceChildren(
      h("button", { class: "m-button is-ghost is-small", type: "button", onClick: () => closePlayer() }, icon(ICON_BACK, "m-tab-glyph"), "Voltar"),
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
