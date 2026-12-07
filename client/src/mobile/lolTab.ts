import type { LolChampSelect, LolCommand, LolState } from "@screenshare-bot/shared";
import { h, icon } from "../desktop/dom.js";
import type { GameData } from "./ddragon.js";
import { ICON_MATCH, ICON_PC, ICON_SEARCHING } from "./icons.js";
import { createRunesPanel } from "./runesPanel.js";

/** Match found, bans and picks. */

export interface LolTab {
  element: HTMLElement;
  show(state: LolState | null, hostOnline: boolean): void;
}

const PHASES: Record<string, { title: string; detail: string }> = {
  None: { title: "No menu", detail: "Entre numa fila no PC para começar." },
  Lobby: { title: "No lobby", detail: "Quando a fila começar, você acompanha por aqui." },
  Matchmaking: { title: "Procurando partida", detail: "A tela de aceitar aparece aqui quando achar." },
  ReadyCheck: { title: "Partida encontrada", detail: "" },
  ChampSelect: { title: "Seleção de campeões", detail: "" },
  GameStart: { title: "Carregando o jogo", detail: "Boa partida!" },
  InProgress: { title: "Em partida", detail: "Boa partida!" },
  EndOfGame: { title: "Fim de jogo", detail: "" },
};

const POSITIONS: Record<string, string> = {
  top: "Topo",
  jungle: "Selva",
  middle: "Meio",
  bottom: "Atirador",
  utility: "Suporte",
};

/** The lane the client assigned you; "" in blind pick and ARAM, which have none. */
const laneName = (position: string | undefined) => POSITIONS[(position ?? "").toLowerCase()] ?? "";

const LOW_TIME_SECONDS = 10;

/** The lane filter over the champion grid, in the League client's order. */
const LANE_FILTERS: { key: string; label: string }[] = [
  { key: "all", label: "Todos" },
  { key: "TOP", label: "Topo" },
  { key: "JUNGLE", label: "Selva" },
  { key: "MIDDLE", label: "Meio" },
  { key: "BOTTOM", label: "Atirador" },
  { key: "UTILITY", label: "Suporte" },
];

/** Champion id to lanes, from the relay; null leaves the filter out. */
async function loadChampionRoles(): Promise<Record<string, string[]> | null> {
  try {
    const response = await fetch("/api/mobile/champion-roles");
    if (!response.ok) return null;
    const body = (await response.json()) as { roles?: Record<string, string[]> };
    return body.roles ?? null;
  } catch {
    return null;
  }
}

export function createLolTab(data: GameData, send: (command: LolCommand) => void): LolTab {
  let champSelect: LolChampSelect | null = null;
  let query = "";
  let gridKey = "";
  let lane = "all";
  let laneForAction: number | null = null;
  let roles: Record<string, string[]> | null = null;

  const autoAccept = h("input", {
    class: "m-toggle",
    type: "checkbox",
    "aria-label": "Aceitar partida automaticamente",
    onChange: () => send({ kind: "set-auto-accept", enabled: autoAccept.checked }),
  });
  const phase = h("div", { class: "m-card m-phase" });
  const readyCheck = h("div", { class: "m-ready", role: "dialog", "aria-label": "Partida encontrada" });
  readyCheck.hidden = true;
  const turn = h("div", { class: "m-turn" });
  const aram = h("div", { class: "m-aram" });
  const teams = h("div", { class: "m-teams" });
  const bans = h("div", { class: "m-bans" });
  const search = h("input", {
    class: "m-input",
    type: "search",
    placeholder: "Buscar campeão",
    onInput: () => {
      query = search.value.trim().toLowerCase();
      renderGrid();
    },
  });
  const laneBar = h("div", { class: "m-lanes", role: "tablist", "aria-label": "Filtrar por rota" });
  laneBar.hidden = true;
  const searchBar = h("div", { class: "m-search" }, search, laneBar);
  void loadChampionRoles().then((loaded) => {
    roles = loaded;
    gridKey = "";
    renderDraft();
  });
  const grid = h("div", { class: "m-grid" });
  const confirm = h("button", { class: "m-button is-block", type: "button", onClick: () => lockIn() });
  const dock = h("div", { class: "m-dock" }, confirm);
  // Runes come after the grid: while picking, the grid matters; once locked in, the
  // grid is gone and the runes sit right under the teams.
  const runesPanel = createRunesPanel(data, send);
  const draft = h("div", {}, turn, aram, teams, bans, searchBar, grid, runesPanel.element, dock);
  const element = h(
    "section",
    {},
    phase,
    h(
      "label",
      { class: "m-card" },
      h("span", { class: "m-card-text" }, h("strong", {}, "Aceitar automaticamente"), h("span", {}, "O Janja aceita assim que achar a partida")),
      autoAccept,
    ),
    readyCheck,
    draft,
  );

  function portrait(championId: number, className = "m-portrait"): HTMLElement {
    const champion = data.champions.get(championId);
    return champion
      ? h("img", { class: className, src: champion.icon, alt: champion.name, loading: "lazy" })
      : h("span", { class: className });
  }

  function lockIn(): void {
    const action = champSelect?.myAction;
    if (!action?.championId) return;
    send({ kind: "champ-action", actionId: action.id, championId: action.championId, lock: true });
  }

  /**
   * The League client sometimes reports no bannable champions at all. Any champion can
   * be banned, so then every one not banned yet is offered (a pick still needs the
   * client's list: only owned champions can be picked).
   */
  function allowedIds(type: "pick" | "ban"): number[] {
    const reported = champSelect?.availableIds ?? [];
    if (type !== "ban" || reported.length > 0) return reported;
    const banned = new Set(champSelect?.bans ?? []);
    return [...data.champions.keys()].filter((id) => !banned.has(id));
  }

  /** A champion the lane data doesn't know yet (a new release) shows in every lane. */
  function playsIn(championId: number): boolean {
    if (lane === "all" || !roles) return true;
    const lanes = roles[String(championId)];
    return !lanes || lanes.includes(lane);
  }

  /** Picks start on your own lane, as in the client; bans on every champion. */
  function renderLanes(action: LolChampSelect["myAction"]): void {
    laneBar.hidden = !roles || !action;
    if (!action) return;
    if (laneForAction !== action.id) {
      laneForAction = action.id;
      const mine = champSelect?.myTeam.find((member) => member.isMe)?.position.toUpperCase() ?? "";
      lane = action.type === "pick" && LANE_FILTERS.some((filter) => filter.key === mine) ? mine : "all";
    }
    laneBar.replaceChildren(
      ...LANE_FILTERS.map((filter) =>
        h(
          "button",
          {
            class: filter.key === lane ? "m-lane is-active" : "m-lane",
            type: "button",
            role: "tab",
            "aria-selected": String(filter.key === lane),
            onClick: () => {
              lane = filter.key;
              renderDraft();
            },
          },
          filter.label,
        ),
      ),
    );
  }

  function renderGrid(): void {
    const action = champSelect?.myAction;
    const ids = action ? allowedIds(action.type) : [];
    // The state arrives every second (the timer); rebuilding the grid then would lose
    // the scroll position and flicker the icons.
    const key = `${action?.id}:${action?.type}:${action?.championId}:${query}:${lane}:${roles !== null}:${ids.join(",")}`;
    if (key === gridKey) return;
    gridKey = key;

    grid.classList.toggle("is-ban", action?.type === "ban");
    const champions = ids
      .flatMap((id) => data.champions.get(id) ?? [])
      .filter((champion) => champion.name.toLowerCase().includes(query))
      .filter((champion) => playsIn(champion.id))
      .sort((a, b) => a.name.localeCompare(b.name));
    grid.replaceChildren(
      ...champions.map((champion) =>
        h(
          "button",
          {
            class: champion.id === action?.championId ? "m-champ is-selected" : "m-champ",
            type: "button",
            onClick: () => {
              if (action) send({ kind: "champ-action", actionId: action.id, championId: champion.id, lock: false });
            },
          },
          portrait(champion.id),
          h("span", {}, champion.name),
        ),
      ),
    );
  }

  function teamColumn(label: string, members: { championId: number; position?: string; isMe?: boolean }[]): HTMLElement {
    return h(
      "div",
      { class: "m-team" },
      h("span", { class: "m-tree-title" }, label),
      ...members.map((member, index) =>
        h(
          "div",
          { class: member.isMe ? "m-team-row is-me" : "m-team-row" },
          portrait(member.championId),
          h(
            "span",
            {},
            member.isMe
              ? ["Você", laneName(member.position)].filter(Boolean).join(" · ")
              : (data.champions.get(member.championId)?.name ||
                  laneName(member.position) ||
                  `Jogador ${index + 1}`),
          ),
        ),
      ),
    );
  }

  /**
   * ARAM and its variants: no picking, the game hands out champions. Yours sits big with
   * the reroll beside it, and the bench below trades it for one given back by the team.
   */
  function renderAram(select: LolChampSelect, mode: NonNullable<LolChampSelect["aram"]>): void {
    const me = select.myTeam.find((member) => member.isMe);
    const mine = me?.championId ? data.champions.get(me.championId) : undefined;
    const reroll = mode.canReroll
      ? h(
          "button",
          {
            class: "m-button m-reroll",
            type: "button",
            disabled: mode.rerollsRemaining <= 0,
            onClick: () => send({ kind: "reroll" }),
          },
          "Rolar de novo",
          h("small", {}, mode.rerollsRemaining === 1 ? "1 restante" : `${mode.rerollsRemaining} restantes`),
        )
      : null;
    const bench = mode.bench.length
      ? h(
          "div",
          { class: "m-bench-grid" },
          ...mode.bench.map((championId) =>
            h(
              "button",
              {
                class: "m-champ",
                type: "button",
                onClick: () => send({ kind: "bench-swap", championId }),
              },
              portrait(championId),
              h("span", {}, data.champions.get(championId)?.name ?? ""),
            ),
          ),
        )
      : h("p", { class: "m-bench-empty" }, "Ninguém no banco ainda. Quem rolar de novo deixa o campeão aqui.");

    aram.replaceChildren(
      h(
        "div",
        { class: "m-aram-mine" },
        portrait(me?.championId ?? 0, "m-portrait is-hero"),
        h("div", { class: "m-aram-name" }, h("span", {}, "Seu campeão"), h("strong", {}, mine?.name ?? "Sorteando…")),
        reroll,
      ),
      h(
        "div",
        { class: "m-bench" },
        h("span", { class: "m-tree-title" }, "Banco · toque para trocar"),
        bench,
      ),
    );
  }

  function renderDraft(): void {
    draft.hidden = champSelect === null;
    if (!champSelect) return;
    const mode = champSelect.aram;
    aram.hidden = !mode;
    draft.classList.toggle("is-aram", Boolean(mode));
    if (mode) renderAram(champSelect, mode);
    const action = champSelect.myAction;
    const isBan = action?.type === "ban";
    const verb = isBan ? "Banir" : "Escolher";
    const myLane = laneName(champSelect.myTeam.find((member) => member.isMe)?.position);

    turn.className = `m-turn${mode ? " is-aram" : action?.inProgress ? (isBan ? " is-ban" : " is-pick") : ""}`;
    turn.replaceChildren(
      mode
        ? h(
            "div",
            { class: "m-turn-text" },
            h("em", { class: "m-turn-lane" }, mode.modeName || "ARAM"),
            h("strong", {}, "Campeões sorteados"),
            h("span", {}, mode.canReroll ? "Troque pelo banco ou role de novo" : "Troque pelo banco"),
          )
        : h(
            "div",
            { class: "m-turn-text" },
            myLane ? h("em", { class: "m-turn-lane" }, `Sua rota: ${myLane}`) : null,
            h("strong", {}, action ? (action.inProgress ? `Sua vez de ${verb.toLowerCase()}` : "Aguarde sua vez") : "Tudo pronto"),
            h("span", {}, action?.inProgress ? "Toque num campeão e confirme" : action ? "Você já pode mostrar sua escolha" : "Sua escolha está confirmada"),
          ),
      h("span", { class: champSelect.secondsLeft <= LOW_TIME_SECONDS ? "m-timer is-low" : "m-timer" }, String(champSelect.secondsLeft)),
    );
    // ARAM hides the other team until the game loads: then only yours is drawn, wide.
    const enemiesKnown = champSelect.theirTeam.some((championId) => championId > 0);
    teams.classList.toggle("is-single", !enemiesKnown && Boolean(mode));
    const columns = [teamColumn("Seu time", champSelect.myTeam)];
    if (enemiesKnown || !mode) columns.push(teamColumn("Inimigos", champSelect.theirTeam.map((championId) => ({ championId }))));
    teams.replaceChildren(...columns);
    bans.replaceChildren(...champSelect.bans.map((id) => portrait(id, "m-portrait is-ban")));
    bans.hidden = champSelect.bans.length === 0;

    searchBar.hidden = !action || Boolean(mode);
    grid.hidden = !action || Boolean(mode);
    renderLanes(action);
    // A rune page being edited brings its own "Salvar" button to the same spot.
    dock.hidden = !action || Boolean(mode) || runesPanel.isEditing();
    confirm.className = `m-button is-block ${isBan ? "is-danger" : "is-primary"}`;
    const chosen = action?.championId ? data.champions.get(action.championId)?.name : null;
    confirm.textContent = chosen ? `${verb} ${chosen}` : `${verb}: toque num campeão`;
    confirm.disabled = !action?.inProgress || !action.championId;
    renderGrid();
  }

  function renderPhase(state: LolState | null, hostOnline: boolean): void {
    const info = !hostOnline
      ? { title: "Janja fechado no PC", detail: "Abra o Janja no PC com a mesma conta do Discord.", svg: ICON_PC }
      : !state?.clientOpen
        ? { title: "LoL fechado", detail: "Abra o cliente do League of Legends no PC.", svg: ICON_MATCH }
        : { ...(PHASES[state.phase] ?? { title: state.phase, detail: "" }), svg: state.phase === "Matchmaking" ? ICON_SEARCHING : ICON_MATCH };
    phase.classList.toggle("is-searching", hostOnline && state?.phase === "Matchmaking");
    phase.hidden = hostOnline && state?.phase === "ChampSelect";
    phase.replaceChildren(
      h("span", { class: "m-phase-icon" }, icon(info.svg, "m-tab-glyph")),
      h("span", { class: "m-card-text" }, h("strong", {}, info.title), info.detail ? h("span", {}, info.detail) : null),
    );
  }

  function renderReadyCheck(state: LolState | null): void {
    const check = state?.readyCheck;
    readyCheck.hidden = !check;
    if (!check) return;
    const answered = check.response !== "None";
    const choices = answered
      ? []
      : [
          h("button", { class: "m-button is-green", type: "button", onClick: () => send({ kind: "accept" }) }, "Aceitar"),
          h("button", { class: "m-button is-danger", type: "button", onClick: () => send({ kind: "decline" }) }, "Recusar"),
        ];
    readyCheck.replaceChildren(
      h("h2", {}, check.response === "Declined" ? "Partida recusada" : answered ? "Partida aceita" : "Partida encontrada!"),
      h("p", {}, answered ? "Esperando os outros jogadores…" : "Responda antes que o tempo acabe."),
      ...choices,
    );
  }

  return {
    element,
    show(state, hostOnline) {
      champSelect = hostOnline ? (state?.champSelect ?? null) : null;
      autoAccept.checked = state?.autoAccept ?? false;
      autoAccept.disabled = !hostOnline;
      renderPhase(state, hostOnline);
      renderReadyCheck(hostOnline ? state : null);
      renderDraft();
      runesPanel.show(champSelect, state?.runePages ?? [], hostOnline && (state?.clientOpen ?? false));
    },
  };
}
