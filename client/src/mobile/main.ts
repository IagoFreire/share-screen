import "../ui/app.css";
import "./mobile.css";
import type { LolState, StoredLogin } from "@screenshare-bot/shared";
import { avatar, h, icon } from "../desktop/dom.js";
import { APP_VERSION, clearCacheAndReload, watchForUpdates } from "./appVersion.js";
import { loadGameData } from "./ddragon.js";
import { ICON_LIVES, ICON_MATCH } from "./icons.js";
import { createLivesTab } from "./livesTab.js";
import { connectLol } from "./lolSocket.js";
import { createLolTab } from "./lolTab.js";

/** Entry point for mobile.html, the installable phone app. */

const LOGIN_KEY = "janja.mobile.login";
const ERROR_TOAST_MS = 4000;

function parseLogin(json: string | null): StoredLogin | null {
  try {
    const login = JSON.parse(json ?? "null") as StoredLogin | null;
    return typeof login?.session === "string" && typeof login.user?.id === "string" ? login : null;
  } catch {
    return null;
  }
}

/** The login the relay's callback left in the URL, else the stored one. */
function takeLogin(): StoredLogin | null {
  const encoded = /^#login=([\w-]+)$/.exec(window.location.hash)?.[1];
  if (encoded) {
    const bytes = Uint8Array.from(atob(encoded.replace(/-/g, "+").replace(/_/g, "/")), (char) => char.charCodeAt(0));
    const json = new TextDecoder().decode(bytes);
    if (parseLogin(json)) localStorage.setItem(LOGIN_KEY, json);
    history.replaceState(null, "", window.location.pathname);
  }
  return parseLogin(localStorage.getItem(LOGIN_KEY));
}

function logOut(): void {
  localStorage.removeItem(LOGIN_KEY);
  window.location.reload();
}

function renderLogin(root: HTMLElement): void {
  const failed = window.location.hash === "#error=login";
  root.replaceChildren(
    h(
      "main",
      { class: "m-login" },
      h("img", { src: "/janja.png", alt: "" }),
      h("h1", {}, "Janja"),
      h("p", {}, "Lives dos seus servidores e o LoL do seu PC, no celular."),
      failed ? h("p", { class: "m-error" }, "O login não funcionou. Tente de novo.") : null,
      h("a", { class: "m-button is-primary", href: "/api/mobile/login" }, "Entrar com Discord"),
    ),
  );
}

interface Tab {
  key: string;
  label: string;
  title: string;
  svg: string;
  element: HTMLElement;
}

async function startApp(root: HTMLElement, login: StoredLogin): Promise<void> {
  root.replaceChildren(h("p", { class: "m-status" }, "Carregando…"));
  // The lives work even if Data Dragon is unreachable; only names and icons are missing.
  const data = await loadGameData().catch(() => ({ champions: new Map(), styles: [], spells: new Map() }));
  const name = login.user.globalName ?? login.user.username;

  let state: LolState | null = null;
  let hostOnline = false;
  const toast = h("p", { class: "m-toast", role: "alert" });
  toast.hidden = true;
  let toastTimer: ReturnType<typeof setTimeout> | undefined;

  function showError(message: string): void {
    toast.textContent = message;
    toast.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast.hidden = true), ERROR_TOAST_MS);
  }

  const pc = h("span", { class: "m-pc" });
  const title = h("h1");
  const matchDot = h("span", { class: "m-tab-dot" });
  matchDot.hidden = true;

  function render(): void {
    pc.classList.toggle("is-online", hostOnline);
    pc.textContent = hostOnline ? "PC conectado" : "PC desconectado";
    matchDot.hidden = !(state?.readyCheck || state?.champSelect?.myAction?.inProgress);
    lol.show(state, hostOnline);
  }

  const protocol = window.location.protocol === "https:" ? "wss" : "ws";
  const socket = connectLol(`${protocol}://${window.location.host}/lol`, login.session, {
    onState: (next) => {
      const found = next.readyCheck?.response === "None" && !state?.readyCheck;
      const draftStarted = next.champSelect !== null && !state?.champSelect;
      state = next;
      buzz.update(next.readyCheck?.response === "None");
      if (found || draftStarted) select("lol");
      render();
    },
    onHost: (online) => {
      hostOnline = online;
      render();
    },
    onError: showError,
    onUnauthorized: logOut,
  });

  const lol = createLolTab(data, socket.command);
  const lives = createLivesTab(login, logOut);
  const tabs: Tab[] = [
    { key: "lives", label: "Lives", title: "Ao vivo", svg: ICON_LIVES, element: lives.element },
    { key: "lol", label: "Partida", title: "Partida", svg: ICON_MATCH, element: lol.element },
  ];
  const buttons = tabs.map((tab) =>
    h(
      "button",
      { class: "m-tab", type: "button", onClick: () => select(tab.key) },
      h("span", { class: "m-tab-icon" }, icon(tab.svg, "m-tab-glyph"), tab.key === "lol" ? matchDot : null),
      tab.label,
    ),
  );
  let selected = "";

  function select(key: string): void {
    if (key === selected) return;
    selected = key;
    tabs.forEach((tab, index) => {
      tab.element.hidden = tab.key !== key;
      buttons[index]!.classList.toggle("is-active", tab.key === key);
      if (tab.key === key) title.textContent = tab.title;
    });
    // The lives come straight from the relay; only the LoL tabs need Janja on the PC.
    pc.hidden = key === "lives";
    lives.setActive(key === "lives");
    window.scrollTo(0, 0);
  }

  const menu = h(
    "div",
    { class: "m-menu" },
    h("p", {}, `Conectado como ${name}`),
    h("button", { class: "is-neutral", type: "button", onClick: () => void clearCacheAndReload() }, "Limpar cache e recarregar"),
    h("button", { type: "button", onClick: () => logOut() }, "Sair da conta"),
    h("p", { class: "m-menu-version" }, `Versão ${APP_VERSION}`),
  );
  // Never mid-pick, mid-answer, mid-live or mid-edit: those wait for the next check.
  watchForUpdates(
    () =>
      state?.champSelect != null ||
      document.querySelector(".m-ready:not([hidden]), .m-theater:not([hidden]), .m-editor") !== null,
  );
  menu.hidden = true;
  document.addEventListener("click", (event) => {
    if (!menu.hidden && !menu.contains(event.target as Node)) menu.hidden = true;
  });

  const tabBar = h("nav", { class: "m-tabs" }, ...buttons);
  root.replaceChildren(
    h(
      "header",
      { class: "m-head" },
      h("div", { class: "m-head-title" }, title, pc),
      h(
        "button",
        {
          class: "m-me",
          type: "button",
          "aria-label": "Sua conta",
          onClick: (event: Event) => {
            event.stopPropagation();
            menu.hidden = !menu.hidden;
          },
        },
        avatar(name, login.user.avatarUrl, login.user.id, "m-avatar"),
      ),
      menu,
    ),
    h("main", { class: "m-main" }, ...tabs.map((tab) => tab.element)),
    toast,
    tabBar,
  );
  // Floating buttons sit right above the tab bar, whose height depends on the phone
  // (home indicator, text size), so measure it instead of guessing.
  new ResizeObserver(() => {
    document.documentElement.style.setProperty("--m-tabbar", `${tabBar.offsetHeight}px`);
  }).observe(tabBar);
  select("lives");
  render();
}

/** Hard enough for a phone on the table: the League client gives 10 seconds to answer. */
const BUZZ_PATTERN = [600, 200, 600, 200, 600];
const BUZZ_EVERY_MS = 2500;
/** Stops on its own even if the answer never arrives. */
const BUZZ_FOR_MS = 12_000;

/**
 * Vibrates over and over while a match waits for an answer. Android only: iPhone
 * browsers have no vibration API at all.
 */
function createBuzzer(): { update(pending: boolean): void } {
  let timer: ReturnType<typeof setInterval> | undefined;
  let startedAt = 0;
  const stop = () => {
    clearInterval(timer);
    timer = undefined;
    navigator.vibrate?.(0);
  };
  return {
    update(pending) {
      if (!pending) {
        if (timer) stop();
        return;
      }
      if (timer || !navigator.vibrate) return;
      startedAt = Date.now();
      navigator.vibrate(BUZZ_PATTERN);
      timer = setInterval(() => {
        if (Date.now() - startedAt > BUZZ_FOR_MS) stop();
        else navigator.vibrate(BUZZ_PATTERN);
      }, BUZZ_EVERY_MS);
    },
  };
}

const buzz = createBuzzer();

const root = document.querySelector<HTMLDivElement>("#app");
if (!root) throw new Error("#app root element not found.");
// updateViaCache "none": the browser always asks the relay for sw.js itself.
void navigator.serviceWorker?.register("/sw.js", { updateViaCache: "none" });
// The login can also arrive as a same-page hash change (a tab already on mobile.html).
window.addEventListener("hashchange", () => {
  if (window.location.hash.startsWith("#login=")) window.location.reload();
});
const login = takeLogin();
if (login) void startApp(root, login);
else renderLogin(root);
