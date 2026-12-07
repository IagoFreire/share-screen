import "../ui/app.css";
import "./mobile.css";
import type { LolState, StoredLogin } from "@screenshare-bot/shared";
import { avatar, h, icon } from "../desktop/dom.js";
import { APP_VERSION, clearCacheAndReload, watchForUpdates } from "./appVersion.js";
import { loadGameData } from "./ddragon.js";
import { createMatchHaptics } from "./haptics.js";
import {
  disableMatchAlerts,
  enableMatchAlerts,
  readMatchAlerts,
  resyncMatchAlerts,
  type MatchAlertsState,
} from "./matchAlerts.js";
import { ICON_LIVES, ICON_MATCH, ICON_PROFILE } from "./icons.js";
import { createLivesTab } from "./livesTab.js";
import { connectLol } from "./lolSocket.js";
import { createLolTab } from "./lolTab.js";
import { createProfileTab } from "./profileTab.js";
import { createInstallButton } from "./install.js";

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

const PAIR_ERRORS: Record<number, string> = {
  401: "Código errado ou vencido. Gere outro no Janja do PC.",
  429: "Muitas tentativas. Espere um minuto e tente de novo.",
};

/** "Entrar com código": the code from the Janja's "Conectar celular" or the Activity's phone button. */
async function pairWithCode(code: string): Promise<void> {
  const response = await fetch("/api/mobile/pair", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ code }),
  });
  if (!response.ok) throw new Error(PAIR_ERRORS[response.status] ?? "Não deu para entrar. Tente de novo.");
  const json = JSON.stringify(await response.json());
  if (!parseLogin(json)) throw new Error("Não deu para entrar. Tente de novo.");
  localStorage.setItem(LOGIN_KEY, json);
  window.location.reload();
}

function pairForm(): HTMLElement {
  const input = h("input", {
    class: "m-input m-pair-input",
    type: "text",
    inputmode: "numeric",
    autocomplete: "one-time-code",
    maxlength: "7",
    placeholder: "000 000",
    "aria-label": "Código de 6 dígitos do PC",
  }) as HTMLInputElement;
  const error = h("p", { class: "m-error", role: "alert" });
  error.hidden = true;
  const submit = h("button", { class: "m-button is-primary", type: "submit" }, "Entrar");
  const form = h(
    "form",
    { class: "m-pair" },
    h("p", {}, "No Janja do PC ou na atividade do Discord, toque no ícone de celular, gere um código e digite aqui."),
    input,
    error,
    submit,
  );
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const code = input.value.replace(/\D/g, "");
    if (code.length !== 6) {
      error.textContent = "O código tem 6 dígitos.";
      error.hidden = false;
      return;
    }
    (submit as HTMLButtonElement).disabled = true;
    error.hidden = true;
    pairWithCode(code).catch((reason: unknown) => {
      error.textContent = reason instanceof Error ? reason.message : String(reason);
      error.hidden = false;
      (submit as HTMLButtonElement).disabled = false;
    });
  });
  return form;
}

function renderLogin(root: HTMLElement): void {
  const failed = window.location.hash === "#error=login";
  const installHelp = h("p", { class: "m-install-help" });
  installHelp.hidden = true;
  const install = createInstallButton((message) => {
    installHelp.textContent = message;
    installHelp.hidden = false;
  });
  const form = pairForm();
  form.hidden = true;
  const showCode = h(
    "button",
    {
      class: "m-button is-ghost",
      type: "button",
      onClick: () => {
        form.hidden = false;
        showCode.hidden = true;
        form.querySelector("input")?.focus();
      },
    },
    "Entrar com código",
  );
  root.replaceChildren(
    h(
      "main",
      { class: "m-login" },
      h("div", { class: "m-login-install" }, install),
      installHelp,
      h("img", { src: "/janja.png", alt: "" }),
      h("h1", {}, "Janja"),
      h("p", {}, "Lives dos seus servidores e o LoL do seu PC, no celular."),
      failed ? h("p", { class: "m-error" }, "O login não funcionou. Tente de novo.") : null,
      h("a", { class: "m-button is-primary", href: "/api/mobile/login" }, "Entrar com Discord"),
      showCode,
      form,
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
  const data = await loadGameData().catch(() => ({ version: "", champions: new Map(), styles: [], spells: new Map() }));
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
    profile.setLive(hostOnline && (state?.clientOpen ?? false));
  }

  const protocol = window.location.protocol === "https:" ? "wss" : "ws";
  const socket = connectLol(`${protocol}://${window.location.host}/lol`, login.session, {
    onState: (next) => {
      const found = next.readyCheck?.response === "None" && !state?.readyCheck;
      const draftStarted = next.champSelect !== null && !state?.champSelect;
      state = next;
      haptics.update(next);
      if (found || draftStarted) select("lol");
      render();
    },
    onHost: (online) => {
      hostOnline = online;
      render();
    },
    onHistory: (history) => profile.show(history),
    onError: showError,
    onUnauthorized: logOut,
  });

  const lol = createLolTab(data, socket.command);
  const lives = createLivesTab(login, logOut);
  const profile = createProfileTab(data);
  const tabs: Tab[] = [
    { key: "lives", label: "Lives", title: "Ao vivo", svg: ICON_LIVES, element: lives.element },
    { key: "lol", label: "LoL", title: "LoL", svg: ICON_MATCH, element: lol.element },
    { key: "profile", label: "Perfil", title: "Perfil", svg: ICON_PROFILE, element: profile.element },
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

  let alerts: MatchAlertsState = "unsupported";
  const ALERT_LABELS: Record<MatchAlertsState, string> = {
    on: "Avisar partidas e lives: ligado",
    off: "Avisar partidas e lives: desligado",
    denied: "Avisos bloqueados nos Ajustes",
    "needs-install": "Avisos: adicione à Tela de Início",
    unsupported: "Avisos indisponíveis aqui",
  };
  const ALERT_HELP: Partial<Record<MatchAlertsState, string>> = {
    denied: "As notificações do Janja estão bloqueadas. Libere em Ajustes > Notificações > Janja.",
    "needs-install": "No iPhone, os avisos só funcionam com o Janja na Tela de Início: Compartilhar > Adicionar à Tela de Início.",
    unsupported: "Este navegador não recebe notificações de sites.",
  };
  const alertsButton = h("button", {
    class: "is-neutral",
    type: "button",
    // Straight from the tap: iOS asks for the permission only inside a user gesture.
    onClick: () => void toggleAlerts(),
  });
  function renderAlerts(): void {
    alertsButton.textContent = ALERT_LABELS[alerts];
  }
  async function toggleAlerts(): Promise<void> {
    const help = ALERT_HELP[alerts];
    if (help) {
      showError(help);
      return;
    }
    try {
      alerts = alerts === "on" ? await disableMatchAlerts(login.session) : await enableMatchAlerts(login.session);
    } catch (error) {
      showError(`Não deu para ligar os avisos: ${(error as Error).message}`);
    }
    renderAlerts();
  }
  renderAlerts();
  void readMatchAlerts().then((state) => {
    alerts = state;
    renderAlerts();
  });
  void resyncMatchAlerts(login.session).catch(() => undefined);

  const menu = h(
    "div",
    { class: "m-menu" },
    h("p", {}, `Conectado como ${name}`),
    alertsButton,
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
  const header = h(
      "header",
      { class: "m-head" },
      h("div", { class: "m-head-title" }, title, pc),
      createInstallButton(showError),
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
    );
  root.replaceChildren(
    header,
    h("main", { class: "m-main" }, ...tabs.map((tab) => tab.element)),
    toast,
    tabBar,
  );
  // Floating buttons sit right above the tab bar, whose height depends on the phone
  // (home indicator, text size), so measure it instead of guessing.
  new ResizeObserver(() => {
    document.documentElement.style.setProperty("--m-tabbar", `${tabBar.offsetHeight}px`);
    document.documentElement.style.setProperty("--m-header", `${header.offsetHeight}px`);
  }).observe(tabBar);
  select("lives");
  render();
}

const haptics = createMatchHaptics();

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
