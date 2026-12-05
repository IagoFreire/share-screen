import type { LolRunePage } from "@screenshare-bot/shared";
import type { Rune, RuneStyle } from "./ddragon.js";

/** The rune tree's rules, apart from the screen that draws it. */

/** The three stat shard rows. Data Dragon doesn't list them, so they live here. */
export const SHARD_ROWS: ReadonlyArray<ReadonlyArray<{ id: number; name: string }>> = [
  [
    { id: 5008, name: "Força adaptativa" },
    { id: 5005, name: "Vel. de ataque" },
    { id: 5007, name: "Aceleração" },
  ],
  [
    { id: 5008, name: "Força adaptativa" },
    { id: 5010, name: "Vel. de movimento" },
    { id: 5001, name: "Vida por nível" },
  ],
  [
    { id: 5011, name: "Vida" },
    { id: 5013, name: "Tenacidade" },
    { id: 5001, name: "Vida por nível" },
  ],
];

export interface SecondaryPick {
  row: number;
  id: number;
}

export interface RuneDraft {
  id?: number;
  name: string;
  styleId: number;
  subStyleId: number;
  /** Keystone plus one per row; 0 where nothing is chosen. */
  primary: number[];
  secondary: SecondaryPick[];
  shards: number[];
}

/** The secondary tree takes two runes from different rows; the oldest pick gives way. */
export function chooseSecondary(picks: SecondaryPick[], row: number, id: number): SecondaryPick[] {
  const others = picks.filter((pick) => pick.row !== row);
  return [...others, { row, id }].slice(-2);
}

export function emptyDraft(styles: RuneStyle[]): RuneDraft {
  return {
    name: "Nova página",
    styleId: styles[0]?.id ?? 0,
    subStyleId: styles[1]?.id ?? 0,
    primary: [0, 0, 0, 0],
    secondary: [],
    shards: [0, 0, 0],
  };
}

export function draftFromPage(page: LolRunePage, styles: RuneStyle[]): RuneDraft {
  const rows = (styleId: number): Rune[][] => styles.find((style) => style.id === styleId)?.rows ?? [];
  const chosen = (row: Rune[] | undefined) => row?.find((rune) => page.selectedPerkIds.includes(rune.id))?.id ?? 0;
  const secondary = rows(page.subStyleId)
    .map((row, index) => ({ row: index, id: chosen(row) }))
    .filter((pick) => pick.row > 0 && pick.id > 0);

  return {
    id: page.id,
    name: page.name,
    styleId: page.primaryStyleId,
    subStyleId: page.subStyleId,
    primary: [0, 1, 2, 3].map((index) => chosen(rows(page.primaryStyleId)[index])),
    secondary: secondary.slice(0, 2),
    shards: page.selectedPerkIds.length === 9 ? page.selectedPerkIds.slice(6) : [0, 0, 0],
  };
}

/** The nine ids in the client's order, or null while something is still missing. */
export function perkIds(draft: RuneDraft): number[] | null {
  const secondary = [...draft.secondary].sort((a, b) => a.row - b.row).map((pick) => pick.id);
  const ids = [...draft.primary, ...secondary, ...draft.shards];
  return ids.length === 9 && ids.every((id) => id > 0) ? ids : null;
}
