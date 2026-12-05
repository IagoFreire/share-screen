import type { LolCommand, LolRunePage } from "@screenshare-bot/shared";
import { h, icon } from "../desktop/dom.js";
import type { GameData, Rune, RuneStyle } from "./ddragon.js";
import { ICON_BACK, ICON_PLUS, ICON_RUNES } from "./icons.js";
import { chooseSecondary, draftFromPage, emptyDraft, perkIds, SHARD_ROWS, type RuneDraft } from "./runeRules.js";

/** The rune pages on the PC, and an editor for one of them. */

export interface RunesTab {
  element: HTMLElement;
  show(pages: LolRunePage[], available: boolean): void;
}

export function createRunesTab(data: GameData, send: (command: LolCommand) => void): RunesTab {
  let pages: LolRunePage[] = [];
  let available = false;
  let draft: RuneDraft | null = null;
  let listKey = "";
  const element = h("section");

  const button = (label: string, className: string, onClick: () => void, ...extra: Node[]) =>
    h("button", { class: `m-button ${className}`, type: "button", onClick }, ...extra, label);
  const styleOf = (id: number) => data.styles.find((style) => style.id === id);

  function edit(next: RuneDraft | null): void {
    draft = next;
    listKey = "";
    render();
  }

  function pageCard(page: LolRunePage): HTMLElement {
    const style = styleOf(page.primaryStyleId);
    const keystone = style?.rows[0]?.find((rune) => page.selectedPerkIds.includes(rune.id));
    const pageIcon = keystone ?? style;
    return h(
      "div",
      { class: "m-card" },
      pageIcon ? h("img", { class: "m-page-icon", src: pageIcon.icon, alt: "" }) : h("span", { class: "m-page-icon" }),
      h(
        "span",
        { class: "m-card-text" },
        h("strong", {}, page.name),
        page.current ? h("span", { class: "m-current" }, "Em uso") : h("span", {}, style?.name ?? "Página de runas"),
      ),
      h(
        "span",
        { class: "m-page-actions" },
        page.current ? null : button("Usar", "is-primary is-small", () => send({ kind: "select-rune-page", id: page.id })),
        page.editable ? button("Editar", "is-small", () => edit(draftFromPage(page, data.styles))) : null,
      ),
    );
  }

  function renderList(): void {
    if (!available) {
      element.replaceChildren(
        h(
          "div",
          { class: "m-empty" },
          icon(ICON_RUNES, "m-empty-icon"),
          h("strong", {}, "Runas indisponíveis"),
          h("span", {}, "Abra o Janja e o cliente do LoL no PC para ver suas páginas."),
        ),
      );
      return;
    }
    element.replaceChildren(
      button("Nova página", "is-primary is-block", () => edit(emptyDraft(data.styles)), icon(ICON_PLUS, "m-tab-glyph")),
      h("h2", { class: "m-section-title" }, `Suas páginas · ${pages.length}`),
      ...pages.map(pageCard),
    );
  }

  function runeRow(runes: readonly Rune[], selected: number, pick: (id: number) => void, keystone = false): HTMLElement {
    return h(
      "div",
      { class: keystone ? "m-runerow is-keystone" : "m-runerow" },
      ...runes.map((rune) =>
        h(
          "button",
          {
            class: rune.id === selected ? "m-rune is-selected" : "m-rune",
            type: "button",
            title: rune.name,
            "aria-label": rune.name,
            "aria-pressed": String(rune.id === selected),
            onClick: () => pick(rune.id),
          },
          h("img", { src: rune.icon, alt: "" }),
        ),
      ),
    );
  }

  function stylePicker(value: number, exclude: number, pick: (id: number) => void): HTMLElement {
    return h(
      "div",
      { class: "m-styles" },
      ...data.styles.map((style: RuneStyle) =>
        h(
          "button",
          {
            class: style.id === value ? "m-style is-selected" : "m-style",
            type: "button",
            disabled: style.id === exclude,
            onClick: () => pick(style.id),
          },
          h("img", { src: style.icon, alt: "" }),
          style.name,
        ),
      ),
    );
  }

  function renderEditor(current: RuneDraft): void {
    const rows = (styleId: number) => styleOf(styleId)?.rows ?? [];
    const name = h("input", { class: "m-input", maxlength: "40", "aria-label": "Nome da página" });
    name.value = current.name;
    // Kept on the draft without re-rendering, which would drop the keyboard.
    name.addEventListener("input", () => (draft = { ...(draft ?? current), name: name.value }));
    const change = (patch: Partial<RuneDraft>) => edit({ ...current, name: name.value, ...patch });

    const pickPrimaryStyle = (styleId: number) =>
      change({
        styleId,
        primary: [0, 0, 0, 0],
        ...(styleId === current.subStyleId
          ? { subStyleId: data.styles.find((style) => style.id !== styleId)?.id ?? 0, secondary: [] }
          : {}),
      });

    const scroll = window.scrollY;
    element.replaceChildren(
      h(
        "div",
        { class: "m-editor" },
        h(
          "div",
          { class: "m-stage-head" },
          button("Voltar", "is-ghost is-small", () => edit(null), icon(ICON_BACK, "m-tab-glyph")),
          current.id === undefined ? null : button("Apagar", "is-danger is-small", () => {
            if (window.confirm(`Apagar a página "${current.name}"?`)) {
              send({ kind: "delete-rune-page", id: current.id! });
              edit(null);
            }
          }),
        ),
        name,
        h(
          "div",
          { class: "m-tree" },
          h("p", { class: "m-tree-title" }, "Principal"),
          stylePicker(current.styleId, 0, pickPrimaryStyle),
          ...rows(current.styleId).map((row, index) =>
            runeRow(
              row,
              current.primary[index] ?? 0,
              (id) => change({ primary: current.primary.map((value, i) => (i === index ? id : value)) }),
              index === 0,
            ),
          ),
        ),
        h(
          "div",
          { class: "m-tree" },
          h("p", { class: "m-tree-title" }, "Secundária · escolha 2"),
          stylePicker(current.subStyleId, current.styleId, (subStyleId) => change({ subStyleId, secondary: [] })),
          ...rows(current.subStyleId)
            .slice(1)
            .map((row, index) =>
              runeRow(row, current.secondary.find((pick) => pick.row === index + 1)?.id ?? 0, (id) =>
                change({ secondary: chooseSecondary(current.secondary, index + 1, id) }),
              ),
            ),
        ),
        h(
          "div",
          { class: "m-tree" },
          h("p", { class: "m-tree-title" }, "Fragmentos"),
          ...SHARD_ROWS.map((row, index) =>
            h(
              "div",
              { class: "m-runerow" },
              ...row.map((shard) =>
                h(
                  "button",
                  {
                    class: current.shards[index] === shard.id ? "m-shard is-selected" : "m-shard",
                    type: "button",
                    onClick: () => change({ shards: current.shards.map((value, i) => (i === index ? shard.id : value)) }),
                  },
                  shard.name,
                ),
              ),
            ),
          ),
        ),
      ),
      h(
        "div",
        { class: "m-dock" },
        button("Salvar e usar", "is-primary is-block", () => {
          const edited = draft ?? current;
          const selectedPerkIds = perkIds(edited);
          if (!selectedPerkIds || !edited.name.trim()) {
            window.alert("Dê um nome e complete todas as runas e fragmentos.");
            return;
          }
          const { id, name: pageName, styleId: primaryStyleId, subStyleId } = edited;
          send({ kind: "save-rune-page", page: { id, name: pageName, primaryStyleId, subStyleId, selectedPerkIds } });
          edit(null);
        }),
      ),
    );
    window.scrollTo(0, scroll);
  }

  function render(): void {
    if (draft) renderEditor(draft);
    else renderList();
  }

  return {
    element,
    show(nextPages, nextAvailable) {
      pages = nextPages;
      available = nextAvailable;
      // An open editor is the user's work: state updates don't redraw over it.
      if (draft) return;
      const key = JSON.stringify([pages, available]);
      if (key === listKey) return;
      listKey = key;
      renderList();
    },
  };
}
