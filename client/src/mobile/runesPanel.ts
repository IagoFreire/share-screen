import type { LolChampSelect, LolCommand, LolRecommendedPage, LolRunePage } from "@screenshare-bot/shared";
import { h } from "../desktop/dom.js";
import type { GameData } from "./ddragon.js";
import { createRunesTab } from "./runesTab.js";

/**
 * Runes in champion select, under the draft once this player has a champion: the
 * client's suggestions for that champion and lane (runes and summoner spells together,
 * like the client's "Recomendador"), then the player's own pages.
 */

export interface RunesPanel {
  element: HTMLElement;
  /** True while a page is being edited: the draft then keeps its own button out of the way. */
  isEditing(): boolean;
  show(champSelect: LolChampSelect | null, pages: LolRunePage[], available: boolean): void;
}

/** The one page the suggestions are written to, so choosing them again doesn't pile up pages. */
const RECOMMENDED_PAGE_NAME = "Janja · Recomendada";

const sameIds = (a: readonly number[], b: readonly number[]) => a.length === b.length && a.every((id, i) => id === b[i]);

/**
 * The spells offered in the picker: those of Summoner's Rift and ARAM, the usual
 * queues. The phone doesn't know this game's mode; the client refuses one that
 * doesn't belong to it, and the phone shows that error.
 */
const PICKER_MODES = ["CLASSIC", "ARAM"];
/** Most used first, as in the client. */
const SPELL_ORDER = [4, 14, 12, 11, 6, 7, 21, 3, 1, 13, 32];

export function createRunesPanel(data: GameData, send: (command: LolCommand) => void): RunesPanel {
  const runes = createRunesTab(data, send);
  const suggestions = h("div", { class: "m-recs" });
  const spellSlots = h("div", { class: "m-spell-slots" });
  const spellPicker = h("div", { class: "m-spell-picker" });
  spellPicker.hidden = true;
  /** The slot (0 or 1) whose spell is being chosen, or null with the picker closed. */
  let choosingSlot: number | null = null;
  let mySpells: number[] = [];
  const pickable = [...data.spells.values()]
    .filter((spell) => spell.modes.some((mode) => PICKER_MODES.includes(mode)))
    .sort((a, b) => (SPELL_ORDER.indexOf(a.id) + 1 || 99) - (SPELL_ORDER.indexOf(b.id) + 1 || 99));
  const element = h(
    "div",
    { class: "m-runes-panel" },
    h("h2", { class: "m-section-title" }, "Feitiços"),
    spellSlots,
    spellPicker,
    h("h2", { class: "m-section-title" }, "Recomendadas"),
    suggestions,
    h("h2", { class: "m-section-title" }, "Suas runas"),
    runes.element,
  );
  element.hidden = true;
  let renderedKey = "";

  const keystoneOf = (page: LolRecommendedPage) =>
    data.styles.find((style) => style.id === page.primaryStyleId)?.rows[0]?.find((rune) => page.selectedPerkIds.includes(rune.id));

  function spellIcons(ids: readonly number[], className = "m-spells"): HTMLElement {
    return h(
      "span",
      { class: className },
      ...ids.flatMap((id) => {
        const spell = data.spells.get(id);
        return spell ? [h("img", { src: spell.icon, alt: spell.name, title: spell.name })] : [];
      }),
    );
  }

  /** Taking the spell that's in the other slot swaps the two, as in the client. */
  function setSpell(slot: number, spellId: number): void {
    const next = [...mySpells];
    const other = slot === 0 ? 1 : 0;
    if (next[other] === spellId) next[other] = next[slot] ?? 0;
    next[slot] = spellId;
    choosingSlot = null;
    renderSpells();
    const [spell1Id, spell2Id] = next;
    if (spell1Id && spell2Id && spell1Id !== spell2Id && !sameIds(next, mySpells)) {
      send({ kind: "set-spells", spell1Id, spell2Id });
    }
  }

  function renderSpells(): void {
    spellSlots.replaceChildren(
      ...[0, 1].map((slot) => {
        const spell = data.spells.get(mySpells[slot] ?? 0);
        return h(
          "button",
          {
            class: choosingSlot === slot ? "m-spell-slot is-active" : "m-spell-slot",
            type: "button",
            "aria-label": `Trocar feitiço ${slot === 0 ? "D" : "F"}`,
            onClick: () => {
              choosingSlot = choosingSlot === slot ? null : slot;
              renderSpells();
            },
          },
          spell ? h("img", { src: spell.icon, alt: "" }) : h("span", { class: "m-spell-empty" }),
          h("span", {}, h("small", {}, slot === 0 ? "D" : "F"), spell?.name ?? "Escolher"),
        );
      }),
    );
    spellPicker.hidden = choosingSlot === null;
    if (choosingSlot === null) return;
    const slot = choosingSlot;
    spellPicker.replaceChildren(
      ...pickable.map((spell) =>
        h(
          "button",
          {
            class: mySpells[slot] === spell.id ? "m-spell is-selected" : "m-spell",
            type: "button",
            onClick: () => setSpell(slot, spell.id),
          },
          h("img", { src: spell.icon, alt: "" }),
          h("span", {}, spell.name),
        ),
      ),
    );
  }

  function choose(page: LolRecommendedPage, pages: LolRunePage[], mySpells: number[]): void {
    const existing = pages.find((candidate) => candidate.name === RECOMMENDED_PAGE_NAME && candidate.editable);
    send({
      kind: "save-rune-page",
      page: {
        id: existing?.id,
        name: RECOMMENDED_PAGE_NAME,
        primaryStyleId: page.primaryStyleId,
        subStyleId: page.subStyleId,
        selectedPerkIds: page.selectedPerkIds,
      },
    });
    const [spell1Id, spell2Id] = page.spellIds;
    if (spell1Id && spell2Id && !sameIds(page.spellIds, mySpells)) send({ kind: "set-spells", spell1Id, spell2Id });
  }

  function card(page: LolRecommendedPage, inUse: boolean, onChoose: () => void): HTMLElement {
    const keystone = keystoneOf(page);
    const style = (id: number) => data.styles.find((candidate) => candidate.id === id);
    return h(
      "button",
      { class: inUse ? "m-rec is-active" : "m-rec", type: "button", onClick: onChoose },
      keystone ? h("img", { class: "m-rec-keystone", src: keystone.icon, alt: keystone.name }) : null,
      h(
        "span",
        { class: "m-rec-styles" },
        ...[page.primaryStyleId, page.subStyleId].flatMap((id) => {
          const found = style(id);
          return found ? [h("img", { src: found.icon, alt: found.name })] : [];
        }),
      ),
      h("strong", {}, page.label || keystone?.name || "Recomendada"),
      spellIcons(page.spellIds),
      h("span", { class: "m-rec-state" }, inUse ? "Em uso" : "Usar"),
    );
  }

  return {
    element,
    isEditing: () => runes.element.querySelector(".m-editor") !== null,
    show(champSelect, pages, available) {
      const me = champSelect?.myTeam.find((member) => member.isMe);
      element.hidden = !me?.championId;
      runes.show(pages, available);
      if (!champSelect || !me?.championId) return;

      const current = pages.find((page) => page.current);
      const key = JSON.stringify([champSelect.recommended, champSelect.mySpells, current?.selectedPerkIds]);
      if (key === renderedKey) return;
      renderedKey = key;

      mySpells = champSelect.mySpells;
      renderSpells();
      suggestions.replaceChildren(
        ...(champSelect.recommended.length > 0
          ? champSelect.recommended.map((page) =>
              card(
                page,
                current !== undefined &&
                  sameIds(current.selectedPerkIds, page.selectedPerkIds) &&
                  sameIds(champSelect.mySpells, page.spellIds),
                () => choose(page, pages, champSelect.mySpells),
              ),
            )
          : [h("p", { class: "m-status" }, "O LoL não trouxe sugestões para esse campeão.")]),
      );
    },
  };
}
