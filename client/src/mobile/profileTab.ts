import type { LolAccount } from "@screenshare-bot/shared";
import { h } from "../desktop/dom.js";

/**
 * The PC's Riot account on DeepLOL, already searched. op.gg, u.gg and most other stats
 * sites refuse to be shown inside another page (X-Frame-Options), DeepLOL allows it;
 * op.gg is still one tap away, in the browser.
 */

export interface ProfileTab {
  element: HTMLElement;
  show(account: LolAccount): void;
  /** The site only loads once the tab is first opened, not with the app. */
  setActive(active: boolean): void;
}

/** "Nome-TAG", the way both sites write a Riot ID in their URLs. */
const riotIdPath = (account: LolAccount) => encodeURIComponent(`${account.gameName}-${account.tagLine}`);

/**
 * DeepLOL only has a desktop layout; it is laid out this wide and scaled down to the
 * phone's width, which keeps its columns side by side and readable.
 */
const SITE_WIDTH_PX = 800;

export const deeplolUrl = (account: LolAccount) =>
  `https://www.deeplol.gg/summoner/${encodeURIComponent(account.region)}/${riotIdPath(account)}`;

export const opggUrl = (account: LolAccount) =>
  `https://op.gg/pt/lol/summoners/${encodeURIComponent(account.region)}/${riotIdPath(account)}`;

export function createProfileTab(): ProfileTab {
  const name = h("strong");
  const opgg = h("a", { class: "m-button is-small", target: "_blank", rel: "noopener" }, "Abrir no op.gg");
  const bar = h("div", { class: "m-profile-bar" }, h("span", { class: "m-card-text" }, name, h("span", {}, "DeepLOL")), opgg);
  const frame = h("iframe", {
    class: "m-profile-frame",
    title: "Perfil no DeepLOL",
    referrerpolicy: "no-referrer",
  }) as HTMLIFrameElement;
  const empty = h(
    "p",
    { class: "m-status" },
    "Abra o LoL no PC, com o Janja aberto, para mostrar o perfil da sua conta aqui.",
  );
  const view = h("div", { class: "m-profile-view" }, frame);
  const element = h("section", { class: "m-profile" }, bar, view, empty);
  element.hidden = true;
  let account: LolAccount | null = null;
  let active = false;

  function fit(): void {
    const scale = view.clientWidth / SITE_WIDTH_PX;
    if (!scale) return;
    frame.style.width = `${SITE_WIDTH_PX}px`;
    frame.style.height = `${view.clientHeight / scale}px`;
    frame.style.transform = `scale(${scale})`;
  }
  new ResizeObserver(fit).observe(view);

  function render(): void {
    bar.hidden = !account;
    view.hidden = !account;
    empty.hidden = account !== null;
    if (!account) return;
    name.textContent = `${account.gameName} #${account.tagLine}`;
    opgg.setAttribute("href", opggUrl(account));
    const url = deeplolUrl(account);
    // Only a new account reloads the site: switching tabs keeps where the user scrolled.
    if (active && frame.getAttribute("src") !== url) frame.setAttribute("src", url);
  }

  return {
    element,
    show(next) {
      account = next;
      render();
    },
    setActive(next) {
      active = next;
      render();
    },
  };
}
