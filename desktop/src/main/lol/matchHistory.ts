import type { LolAccount, LolMatch, LolMatchHistory } from "@screenshare-bot/shared";
import type { LcuRequest } from "./lcu";

/**
 * The logged-in account's last games, read from the League client for the phone's match
 * history. The client's list only describes this player; each game's own page adds the
 * other nine, so it is read once per game (games never change) and kept in a cache.
 */

export const HISTORY_SIZE = 20;
/** A game whose own page keeps failing is kept as the list describes it after this many tries. */
export const FULL_READ_ATTEMPTS = 3;

type Raw = Record<string, unknown>;

const isRaw = (value: unknown): value is Raw => typeof value === "object" && value !== null;
const list = (value: unknown): Raw[] => (Array.isArray(value) ? value.filter(isRaw) : []);
const num = (value: unknown): number => (typeof value === "number" && Number.isFinite(value) ? value : 0);
const str = (value: unknown): string => (typeof value === "string" ? value : "");
const ITEM_SLOTS = [0, 1, 2, 3, 4, 5, 6];

/** The Riot account; null until the client knows it (or without a Riot ID). */
export function mapAccount(summoner: unknown, locale: unknown): LolAccount | null {
  if (!isRaw(summoner)) return null;
  const gameName = str(summoner.gameName);
  const tagLine = str(summoner.tagLine);
  if (!gameName || !tagLine) return null;
  const region = isRaw(locale) ? str(locale.region).toLowerCase() : "";
  return {
    gameName,
    tagLine,
    region: region || "br",
    profileIconId: num(summoner.profileIconId),
    level: num(summoner.summonerLevel),
  };
}

function participantPuuids(game: Raw): Map<number, string> {
  return new Map(
    list(game.participantIdentities).map((identity) => [
      num(identity.participantId),
      str(isRaw(identity.player) ? identity.player.puuid : ""),
    ]),
  );
}

/**
 * Shapes one game from `puuid`'s side. The list's games hold only that player; a game's
 * own page holds all ten, which also gives the team's kills and both teams' champions.
 */
export function mapGame(game: unknown, puuid: string): LolMatch | null {
  if (!isRaw(game)) return null;
  const participants = list(game.participants);
  const puuids = participantPuuids(game);
  const me =
    participants.find((participant) => puuids.get(num(participant.participantId)) === puuid) ??
    (participants.length === 1 ? participants[0] : undefined);
  if (!me) return null;

  const stats = isRaw(me.stats) ? me.stats : {};
  const teamId = num(me.teamId);
  const team = participants.filter((participant) => num(participant.teamId) === teamId);
  const others = participants.filter((participant) => num(participant.teamId) !== teamId);
  const statOf = (participant: Raw, key: string) => num(isRaw(participant.stats) ? participant.stats[key] : 0);

  return {
    gameId: num(game.gameId),
    queueId: num(game.queueId),
    gameMode: str(game.gameMode),
    startedAt: num(game.gameCreation),
    durationSeconds: num(game.gameDuration),
    win: stats.win === true,
    remake: stats.gameEndedInEarlySurrender === true,
    championId: num(me.championId),
    champLevel: num(stats.champLevel),
    spellIds: [num(me.spell1Id), num(me.spell2Id)],
    keystoneId: num(stats.perk0),
    subStyleId: num(stats.perkSubStyle),
    kills: num(stats.kills),
    deaths: num(stats.deaths),
    assists: num(stats.assists),
    teamKills: team.reduce((sum, participant) => sum + statOf(participant, "kills"), 0),
    cs: num(stats.totalMinionsKilled) + num(stats.neutralMinionsKilled),
    items: ITEM_SLOTS.map((slot) => num(stats[`item${slot}`])),
    allies: team.map((participant) => num(participant.championId)),
    enemies: others.map((participant) => num(participant.championId)),
  };
}

async function get(request: LcuRequest, apiPath: string): Promise<unknown> {
  const response = await request("GET", apiPath);
  return response.status === 200 ? response.body : null;
}

/** Null while the client has nobody logged in yet. */
export async function readMatchHistory(
  request: LcuRequest,
  /** Games already read in full, by `${puuid}:${gameId}` (the same game differs per player). */
  cache: Map<string, LolMatch>,
  now: number,
  /** Failed reads of a game's own page, by the same key as `cache`. */
  failures: Map<string, number> = new Map(),
): Promise<LolMatchHistory | null> {
  const [summoner, locale] = await Promise.all([
    get(request, "/lol-summoner/v1/current-summoner"),
    get(request, "/riotclient/region-locale"),
  ]);
  const account = mapAccount(summoner, locale);
  const puuid = isRaw(summoner) ? str(summoner.puuid) : "";
  if (!account || !puuid) return null;

  const body = await get(
    request,
    `/lol-match-history/v1/products/lol/${encodeURIComponent(puuid)}/matches?begIndex=0&endIndex=${HISTORY_SIZE - 1}`,
  );
  const games = isRaw(body) && isRaw(body.games) ? list(body.games.games) : [];

  const matches: LolMatch[] = [];
  for (const game of games.slice(0, HISTORY_SIZE)) {
    const gameId = num(game.gameId);
    const key = `${puuid}:${gameId}`;
    const known = cache.get(key);
    if (known) {
      matches.push(known);
      continue;
    }
    const full = mapGame(await get(request, `/lol-match-history/v1/games/${gameId}`), puuid);
    const match = full ?? mapGame(game, puuid);
    if (!match) continue;
    // A game read in full is final; one from the list alone is retried a few times, then kept.
    if (full) {
      cache.set(key, full);
      failures.delete(key);
    } else {
      const failed = (failures.get(key) ?? 0) + 1;
      failures.set(key, failed);
      if (failed >= FULL_READ_ATTEMPTS) cache.set(key, match);
    }
    matches.push(match);
  }
  matches.sort((a, b) => b.startedAt - a.startedAt);

  return { account, matches, updatedAt: now };
}

/** Accepts only what a saved history file could hold; anything else is ignored. */
export function parseSavedHistory(text: string): LolMatchHistory | null {
  try {
    const value = JSON.parse(text) as unknown;
    if (!isRaw(value) || !isRaw(value.account) || !Array.isArray(value.matches)) return null;
    const account = mapAccount(
      { ...value.account, summonerLevel: value.account.level },
      { region: value.account.region },
    );
    return account ? { account, matches: value.matches as LolMatch[], updatedAt: num(value.updatedAt) } : null;
  } catch {
    return null;
  }
}
