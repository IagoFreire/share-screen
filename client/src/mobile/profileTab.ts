import type { LolAccount, LolMatch, LolMatchHistory } from "@screenshare-bot/shared";
import { h } from "../desktop/dom.js";
import { itemIcon, profileIcon, type GameData } from "./ddragon.js";
import {
  csPerMinute,
  formatAgo,
  formatDuration,
  kdaRatio,
  killParticipation,
  matchResult,
  queueName,
  RESULT_LABELS,
} from "./matchFormat.js";

/**
 * The last games of the Riot account logged in on the PC (or the last one that was), laid
 * out like op.gg: result, queue and time on top; champion, spells, runes, K/D/A, kill share
 * and CS below; items and both teams' champions at the bottom. op.gg itself is one tap away.
 */

export interface ProfileTab {
  element: HTMLElement;
  show(history: LolMatchHistory): void;
  /** Whether the League client is open right now, or the history is the last one kept. */
  setLive(live: boolean): void;
}

const ITEM_SLOTS = 7;
const TEAM_SIZE = 5;

export const opggUrl = (account: Pick<LolAccount, "gameName" | "tagLine" | "region">) =>
  `https://op.gg/pt/lol/summoners/${encodeURIComponent(account.region)}/${encodeURIComponent(`${account.gameName}-${account.tagLine}`)}`;

export function createProfileTab(data: GameData): ProfileTab {
  const header = h("div", { class: "m-history-head" });
  const list = h("div", { class: "m-history-list" });
  const empty = h(
    "p",
    { class: "m-status" },
    "Abra o LoL no PC, com o Janja aberto, para ver o histórico de partidas da sua conta aqui.",
  );
  const element = h("section", { class: "m-history", "aria-label": "Histórico de partidas" }, header, list, empty);
  element.hidden = true;
  let current: LolMatchHistory | null = null;
  let live = false;

  const img = (src: string, alt: string, className: string) => h("img", { class: className, src, alt, loading: "lazy" });
  const blank = (className: string) => h("span", { class: `${className} is-empty` });

  function champion(id: number, className: string): HTMLElement {
    const found = data.champions.get(id);
    return found ? img(found.icon, found.name, className) : blank(className);
  }

  function runeIcons(match: LolMatch): HTMLElement {
    const keystone = data.styles.flatMap((style) => style.rows[0] ?? []).find((rune) => rune.id === match.keystoneId);
    const sub = data.styles.find((style) => style.id === match.subStyleId);
    return h(
      "span",
      { class: "m-match-runes" },
      keystone ? img(keystone.icon, keystone.name, "is-keystone") : blank("is-keystone"),
      sub ? img(sub.icon, sub.name, "is-sub") : blank("is-sub"),
    );
  }

  function spellIcons(match: LolMatch): HTMLElement {
    return h(
      "span",
      { class: "m-match-spells" },
      ...match.spellIds.map((id) => {
        const spell = data.spells.get(id);
        return spell ? img(spell.icon, spell.name, "") : blank("");
      }),
    );
  }

  function items(match: LolMatch): HTMLElement {
    const slots = Array.from({ length: ITEM_SLOTS }, (_, slot) => match.items[slot] ?? 0);
    return h(
      "span",
      { class: "m-match-items" },
      ...slots.map((id, slot) => {
        const className = slot === ITEM_SLOTS - 1 ? "is-trinket" : "";
        return id > 0 && data.version ? img(itemIcon(data, id), "", className) : blank(className);
      }),
    );
  }

  function teams(match: LolMatch): HTMLElement {
    const row = (ids: number[], mine: boolean) =>
      h(
        "span",
        { class: "m-match-team" },
        ...Array.from({ length: TEAM_SIZE }, (_, index) => {
          const id = ids[index] ?? 0;
          return champion(id, mine && id === match.championId ? "is-me" : "");
        }),
      );
    return h("span", { class: "m-match-teams" }, row(match.allies, true), row(match.enemies, false));
  }

  function card(match: LolMatch, now: number): HTMLElement {
    const result = matchResult(match);
    return h(
      "article",
      { class: `m-match is-${result}` },
      h(
        "div",
        { class: "m-match-top" },
        h("strong", { class: "m-match-result" }, RESULT_LABELS[result]),
        h("span", {}, formatDuration(match.durationSeconds)),
        h("span", { class: "m-match-queue" }, queueName(match)),
        h("span", { class: "m-match-ago" }, formatAgo(match.startedAt, now)),
      ),
      h(
        "div",
        { class: "m-match-body" },
        h(
          "span",
          { class: "m-match-champ" },
          champion(match.championId, "m-match-portrait"),
          h("span", { class: "m-match-level" }, String(match.champLevel)),
        ),
        spellIcons(match),
        runeIcons(match),
        h(
          "span",
          { class: "m-match-kda" },
          h("strong", {}, `${match.kills} / `, h("em", {}, String(match.deaths)), ` / ${match.assists}`),
          h("span", {}, kdaRatio(match)),
        ),
        h(
          "span",
          { class: "m-match-stats" },
          h("span", { class: "is-kp" }, `P/Abate ${killParticipation(match)}%`),
          h("span", {}, `CS ${match.cs} (${csPerMinute(match)})`),
        ),
      ),
      h("div", { class: "m-match-bottom" }, items(match), teams(match)),
    );
  }

  function render(): void {
    header.hidden = !current;
    list.hidden = !current;
    empty.hidden = current !== null;
    if (!current) return;
    const { account, matches } = current;
    const now = Date.now();
    header.replaceChildren(
      account.profileIconId && data.version
        ? img(profileIcon(data, account.profileIconId), "", "m-history-icon")
        : blank("m-history-icon"),
      h(
        "span",
        { class: "m-card-text" },
        h("strong", {}, `${account.gameName} #${account.tagLine}`),
        h("span", {}, live ? `Nível ${account.level} · no PC agora` : `Nível ${account.level} · última conta usada no PC`),
      ),
      h("a", { class: "m-button is-small", href: opggUrl(account), target: "_blank", rel: "noopener" }, "op.gg"),
    );
    list.replaceChildren(
      ...(matches.length > 0
        ? matches.map((match) => card(match, now))
        : [h("p", { class: "m-status" }, "Nenhuma partida recente nessa conta.")]),
    );
  }
  render();

  return {
    element,
    show(history) {
      current = history;
      render();
    },
    setLive(next) {
      if (next === live) return;
      live = next;
      render();
    },
  };
}
