// Player styles come from the shared stylesheet; desktop.css lays the app around it.
// Imported from JS for the same cache-busting reason as main.ts.
import "../ui/app.css";
import "./desktop.css";
// Fingerprinted by Vite, like present.ts's copy, so a changed sound is never served stale.
import doorKnockUrl from "../../assets/DoorKnock.mp3";
import type { AlertSound, DesktopApi, StoredLogin } from "@screenshare-bot/shared";
import { browserAlertPlayer } from "../alertSounds.js";
import { startDesktopBroadcast, type LiveAudience } from "./broadcast.js";
import { h } from "./dom.js";
import { relayWsUrl, startDesktopApp, voiceWsUrl, type DesktopApp } from "./desktopApp.js";
import { createJoinChime, playJoinChime } from "./joinChime.js";
import { createLiveController, type BroadcastTarget } from "./liveController.js";
import { renderLoginScreen } from "./views/loginScreen.js";
import { titleBar } from "./views/shell.js";
import { confirmDialog, openTransmitModal } from "./views/transmitModal.js";
import { createUpdateControl } from "./views/updateControl.js";
import { createVoiceUi } from "./views/voiceUi.js";
import { startVoiceSession } from "../voice/voiceSession.js";
import { askVote } from "../ui/votePoll.js";
import { browserVoteMemory } from "../ui/voteMemory.js";

/** Electron keeps localStorage in the app's data folder, so this outlives restarts. */
const voteMemory = browserVoteMemory();

/**
 * Entry point for desktop.html -- the page the Janja desktop app (Electron)
 * loads into its window. Outside the app there is no `window.desktop` bridge, so the
 * page only says where it belongs.
 */

function startLoggedIn(api: DesktopApi, content: HTMLElement, login: StoredLogin): void {
  let audience: LiveAudience | null = null;
  /** The knock, or Windows' own device sounds read from this PC (alertSounds.ts). */
  const playAlert = browserAlertPlayer(doorKnockUrl, api.alertSound ? (sound) => api.alertSound!(sound) : undefined);
  // Assigned right below; the hooks only run after the app has started.
  let app: DesktopApp | null = null;
  /** "Someone opened your live" (joinChime.ts). */
  const joinChime = createJoinChime({ now: () => Date.now(), play: playJoinChime });

  function onAlert(sound: AlertSound): void {
    playAlert(sound);
    // Only the knock says who it was: a device sound has to pass for the real thing.
    if (sound === "knock" && document.hidden) api.notify("Alguém bateu na porta", "Abra a Janja para ver.");
  }

  const live = createLiveController({
    startBroadcast: (sourceId, quality, target, audio) =>
      startDesktopBroadcast(sourceId, quality, target, {
        wsUrl: relayWsUrl(),
        userId: login.user.id,
        session: login.session,
        audio,
        appAudio: api.appAudio,
        selectSource: (id, options) => api.selectSource(id, options),
        onAudience: (next) => {
          joinChime.onAudience(next);
          audience = next;
          app?.refreshUserPanel();
        },
        onAlert,
        onInterrupted: (message) => api.notify("Sua transmissão parou", message),
      }),
    setLive: (isLive) => api.setLive(isLive),
    confirmLeave: () =>
      confirmDialog({
        title: "Você saiu de onde está transmitindo",
        text: "Sua transmissão continua no ar para quem está lá. Quer encerrar agora?",
        confirmLabel: "Encerrar transmissão",
        cancelLabel: "Continuar transmitindo",
      }),
  });

  function openTransmit(place: BroadcastTarget & { name: string }): void {
    openTransmitModal(api, {
      channelName: place.name,
      onGoLive: (sourceId, quality, audio) =>
        live.goLive(sourceId, quality, { roomId: place.roomId, guildId: place.guildId }, audio),
    });
  }

  /**
   * "Compartilhar tela" in the Discord Activity, routed here by the relay: come to the
   * front and offer the transmit dialog for the Activity's channel. Already live (or a
   * dialog already open), the window just comes up -- nothing is ended for you.
   */
  function openTransmitFromActivity(target: BroadcastTarget): void {
    if (api.focusWindow) api.focusWindow();
    else api.notify("Compartilhar tela", "Abra a Janja para escolher o que transmitir.");
    if (live.isLive || document.querySelector(".desk-modal")) return;
    const here = app?.transmitPlace();
    openTransmit({ ...target, name: here?.roomId === target.roomId ? here.name : "canal de voz" });
  }

  const voiceRooms = startVoiceSession({
    url: voiceWsUrl(),
    session: login.session,
    name: login.user.globalName ?? login.user.username,
    avatarUrl: login.user.avatarUrl,
    onSessionInvalid: () => app?.logOut(),
    onOpenTransmit: openTransmitFromActivity,
  });
  // The same request when Janja was closed: the browser tab fired a janja:// link.
  api.onOpenTransmitRequested?.(openTransmitFromActivity);

  app = startDesktopApp(content, api, login, {
    onTransmit: () => {
      if (live.isLive) {
        live.end();
        return;
      }
      const place = app?.transmitPlace();
      if (place) openTransmit(place);
    },
    isLive: () => live.isLive,
    audience: () => (live.isLive ? audience : null),
    beforeLogout: () => {
      live.end();
      voiceRooms.close();
      voteMemory.forget(login.user.id); // the next login answers the poll again
    },
    voiceRooms: createVoiceUi(voiceRooms),
    voiceSession: voiceRooms,
  });

  live.onChange(() => {
    if (!live.isLive) {
      audience = null;
      joinChime.reset();
    }
    app?.refreshUserPanel();
  });
  app.onWhereabouts((where) => void live.onWhereabouts(where));
  api.onEndLiveRequested(() => live.end());
}

async function boot(api: DesktopApi, content: HTMLElement): Promise<void> {
  const stored = await api.getStoredLogin().catch(() => null);

  // The poll runs until a user gets through once (ui/voteMemory.ts); logging out makes
  // them answer again. A Lula vote closes the window, which quits the app.
  if (!stored || !voteMemory.hasPassed(stored.user.id)) {
    if ((await askVote(content, { noun: "a Janja" })) === "lula") {
      api.windowControls.close();
      return;
    }
    if (stored) voteMemory.remember(stored.user.id);
  }

  if (stored) {
    startLoggedIn(api, content, stored);
    return;
  }
  renderLoginScreen(
    content,
    async () => {
      const login = await api.login();
      voteMemory.remember(login.user.id); // answered the poll just before logging in
      startLoggedIn(api, content, login);
    },
    () => void api.cancelLogin(),
    api.loginWithCode
      ? async (code) => {
          const login = await api.loginWithCode!(code);
          voteMemory.remember(login.user.id);
          startLoggedIn(api, content, login);
        }
      : undefined,
  );
}

function main(): void {
  const root = document.querySelector<HTMLDivElement>("#app");
  if (!root) throw new Error("#app root element not found.");
  document.body.classList.add("desktop");

  const api = window.desktop ?? null;
  const content = h("div", { class: "desk-content" });
  // Apps from before 0.6.0 have no update bridge; they update themselves at launch.
  root.replaceChildren(titleBar(api?.windowControls ?? null, api?.updates ? createUpdateControl(api.updates) : null), content);

  if (!api) {
    content.replaceChildren(h("p", { class: "desk-outside" }, "Abra esta página pelo app Janja."));
    return;
  }
  void boot(api, content);
}

main();
