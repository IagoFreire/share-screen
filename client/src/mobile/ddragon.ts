/** Champion and rune names and icons from Data Dragon, Riot's public static data. */

const BASE = "https://ddragon.leagueoflegends.com";

export interface Champion {
  id: number;
  name: string;
  icon: string;
}

export interface Rune {
  id: number;
  name: string;
  icon: string;
}

export interface RuneStyle {
  id: number;
  name: string;
  icon: string;
  /** Row 0 holds the keystones. */
  rows: Rune[][];
}

export interface SummonerSpell {
  id: number;
  name: string;
  icon: string;
  /** Game modes it can be taken in, e.g. CLASSIC (Summoner's Rift) or ARAM. */
  modes: string[];
}

export interface GameData {
  /** Data Dragon's version, for icons fetched by id (items, profile icons); "" when offline. */
  version: string;
  champions: Map<number, Champion>;
  styles: RuneStyle[];
  spells: Map<number, SummonerSpell>;
}

interface RawRune {
  id: number;
  name: string;
  icon: string;
}

async function getJson<T>(url: string): Promise<T> {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`Data Dragon HTTP ${response.status}`);
  return (await response.json()) as T;
}

/** An item's icon; items aren't loaded up front, only drawn by id. */
export const itemIcon = (data: GameData, id: number) => `${BASE}/cdn/${data.version}/img/item/${id}.png`;
export const profileIcon = (data: GameData, id: number) => `${BASE}/cdn/${data.version}/img/profileicon/${id}.png`;

export async function loadGameData(): Promise<GameData> {
  const [version] = await getJson<string[]>(`${BASE}/api/versions.json`);
  const data = `${BASE}/cdn/${version}/data/pt_BR`;
  const [champions, styles, spells] = await Promise.all([
    getJson<{ data: Record<string, { key: string; id: string; name: string }> }>(`${data}/champion.json`),
    getJson<(RawRune & { slots: { runes: RawRune[] }[] })[]>(`${data}/runesReforged.json`),
    getJson<{ data: Record<string, { key: string; name: string; modes: string[]; image: { full: string } }> }>(
      `${data}/summoner.json`,
    ),
  ]);
  const rune = (raw: RawRune): Rune => ({ id: raw.id, name: raw.name, icon: `${BASE}/cdn/img/${raw.icon}` });

  return {
    version,
    champions: new Map(
      Object.values(champions.data).map((champion) => [
        Number(champion.key),
        {
          id: Number(champion.key),
          name: champion.name,
          icon: `${BASE}/cdn/${version}/img/champion/${champion.id}.png`,
        },
      ]),
    ),
    styles: styles.map((style) => ({ ...rune(style), rows: style.slots.map((slot) => slot.runes.map(rune)) })),
    spells: new Map(
      Object.values(spells.data).map((spell) => [
        Number(spell.key),
        {
          id: Number(spell.key),
          name: spell.name,
          icon: `${BASE}/cdn/${version}/img/spell/${spell.image.full}`,
          modes: spell.modes,
        },
      ]),
    ),
  };
}
