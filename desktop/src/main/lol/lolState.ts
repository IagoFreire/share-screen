import type {
  LolAccount,
  LolActionType,
  LolChampSelect,
  LolChampSelectAction,
  LolRecommendedPage,
  LolRunePage,
  LolState,
} from "@screenshare-bot/shared";
import type { LcuRequest } from "./lcu";

/** Reads the client's current situation and shapes it into the LolState the phone draws. */

type Raw = Record<string, unknown>;

const isRaw = (value: unknown): value is Raw => typeof value === "object" && value !== null;
const list = (value: unknown): Raw[] => (Array.isArray(value) ? value.filter(isRaw) : []);
const num = (value: unknown): number => (typeof value === "number" && Number.isFinite(value) ? value : 0);
const str = (value: unknown): string => (typeof value === "string" ? value : "");
const ids = (value: unknown): number[] => (Array.isArray(value) ? value.map(num).filter((id) => id > 0) : []);

export function mapReadyCheck(body: unknown): LolState["readyCheck"] {
  if (!isRaw(body) || body.state !== "InProgress") return null;
  const response = body.playerResponse;
  return { response: response === "Accepted" || response === "Declined" ? response : "None" };
}

/** This player's turn if it is one, else their next unfinished action (picks can be shown early). */
function myAction(session: Raw, cellId: number): LolChampSelectAction | null {
  const turns = Array.isArray(session.actions) ? session.actions : [];
  const mine = turns
    .flatMap(list)
    .filter((action) => action.actorCellId === cellId && action.completed !== true)
    .filter((action) => action.type === "pick" || action.type === "ban");
  const action =
    mine.find((candidate) => candidate.isInProgress === true) ??
    mine.find((candidate) => candidate.type === "pick") ??
    mine[0];
  if (!action) return null;
  return {
    id: num(action.id),
    type: action.type as LolActionType,
    championId: num(action.championId),
    inProgress: action.isInProgress === true,
  };
}

export function mapChampSelect(session: unknown, pickable: unknown, bannable: unknown): LolChampSelect | null {
  if (!isRaw(session) || !Array.isArray(session.myTeam)) return null;
  const cellId = num(session.localPlayerCellId);
  const me = list(session.myTeam).find((member) => member.cellId === cellId);
  const timer = isRaw(session.timer) ? session.timer : {};
  const action = myAction(session, cellId);

  const completed = (Array.isArray(session.actions) ? session.actions : [])
    .flatMap(list)
    .filter((entry) => entry.completed === true && num(entry.championId) > 0);
  const bans = completed.filter((entry) => entry.type === "ban").map((entry) => num(entry.championId));
  const picked = completed.filter((entry) => entry.type === "pick").map((entry) => num(entry.championId));
  const taken = new Set([...bans, ...picked]);
  const allowed = action ? ids(action.type === "ban" ? bannable : pickable) : [];

  return {
    timerPhase: str(timer.phase),
    secondsLeft: Math.max(0, Math.floor(num(timer.adjustedTimeLeftInPhase) / 1000)),
    myAction: action,
    myTeam: list(session.myTeam).map((member) => ({
      championId: num(member.championId) || num(member.championPickIntent),
      position: str(member.assignedPosition),
      isMe: member.cellId === cellId,
    })),
    theirTeam: list(session.theirTeam).map((member) => num(member.championId)),
    bans,
    availableIds: allowed.filter((id) => !taken.has(id)),
    mySpells: [num(me?.spell1Id), num(me?.spell2Id)],
    recommended: [],
  };
}

const RUNE_PAGE_PERKS = 9;

/** The client's suggested pages; only complete ones, since the phone saves them as they are. */
export function mapRecommended(body: unknown): LolRecommendedPage[] {
  return list(body)
    .map((page) => {
      const keystone = isRaw(page.keystone) ? page.keystone : {};
      return {
        label: str(keystone.recommendationDescriptor) || str(page.primaryRecommendationAttribute),
        primaryStyleId: num(page.primaryPerkStyleId),
        subStyleId: num(page.secondaryPerkStyleId),
        selectedPerkIds: list(page.perks).map((perk) => num(perk.id)),
        spellIds: ids(page.summonerSpellIds),
      };
    })
    .filter(
      (page) =>
        page.primaryStyleId > 0 &&
        page.subStyleId > 0 &&
        page.selectedPerkIds.length === RUNE_PAGE_PERKS &&
        page.selectedPerkIds.every((id) => id > 0),
    );
}

/** Summoner's Rift, when the game's map can't be read. */
const DEFAULT_MAP_ID = 11;
/**
 * Suggestions only change with the champion, lane or map, but the state is read every
 * second: keep the last answer instead of asking the client each time.
 */
let recommendedCache: { key: string; pages: LolRecommendedPage[] } | null = null;

async function readRecommended(request: LcuRequest, champSelect: LolChampSelect): Promise<LolRecommendedPage[]> {
  const me = champSelect.myTeam.find((member) => member.isMe);
  if (!me?.championId) return [];
  // Blind and ARAM have no assigned lane; the client files those suggestions under NONE.
  const position = me.position || "NONE";
  const gameflow = await get(request, "/lol-gameflow/v1/session");
  const gameData = isRaw(gameflow) && isRaw(gameflow.gameData) ? gameflow.gameData : {};
  const mapId = (isRaw(gameData.queue) ? num(gameData.queue.mapId) : 0) || DEFAULT_MAP_ID;
  const key = `${me.championId}:${position}:${mapId}`;
  if (recommendedCache?.key === key) return recommendedCache.pages;

  const pages = mapRecommended(
    await get(request, `/lol-perks/v1/recommended-pages/champion/${me.championId}/position/${position}/map/${mapId}`),
  );
  recommendedCache = { key, pages };
  return pages;
}

export function mapRunePages(body: unknown): LolRunePage[] {
  return list(body).map((page) => ({
    id: num(page.id),
    name: str(page.name),
    primaryStyleId: num(page.primaryStyleId),
    subStyleId: num(page.subStyleId),
    selectedPerkIds: ids(page.selectedPerkIds),
    current: page.current === true,
    editable: page.isEditable !== false,
  }));
}

export function closedState(autoAccept: boolean): LolState {
  return { clientOpen: false, phase: "None", autoAccept, readyCheck: null, champSelect: null, runePages: [] };
}

async function get(request: LcuRequest, apiPath: string): Promise<unknown> {
  const response = await request("GET", apiPath);
  return response.status === 200 ? response.body : null;
}

/** Rejects when the client doesn't answer (closed or restarting). */
export async function readLolState(
  request: LcuRequest,
  autoAccept: boolean,
  runePages: LolRunePage[],
): Promise<LolState> {
  const phase = str(await get(request, "/lol-gameflow/v1/gameflow-phase")) || "None";
  const readyCheck =
    phase === "ReadyCheck" ? mapReadyCheck(await get(request, "/lol-matchmaking/v1/ready-check")) : null;

  let champSelect: LolChampSelect | null = null;
  if (phase === "ChampSelect") {
    const [session, pickable, bannable] = await Promise.all([
      get(request, "/lol-champ-select/v1/session"),
      get(request, "/lol-champ-select/v1/pickable-champion-ids"),
      get(request, "/lol-champ-select/v1/bannable-champion-ids"),
    ]);
    champSelect = mapChampSelect(session, pickable, bannable);
    if (champSelect) champSelect = { ...champSelect, recommended: await readRecommended(request, champSelect) };
  } else {
    recommendedCache = null;
  }

  return { clientOpen: true, phase, autoAccept, readyCheck, champSelect, runePages };
}

/** The logged-in Riot account; null until the client knows it (or without a Riot ID). */
export function mapAccount(summoner: unknown, locale: unknown): LolAccount | null {
  if (!isRaw(summoner)) return null;
  const gameName = str(summoner.gameName);
  const tagLine = str(summoner.tagLine);
  if (!gameName || !tagLine) return null;
  const region = isRaw(locale) ? str(locale.region).toLowerCase() : "";
  return { gameName, tagLine, region: region || "br" };
}

export async function readAccount(request: LcuRequest): Promise<LolAccount | null> {
  const [summoner, locale] = await Promise.all([
    get(request, "/lol-summoner/v1/current-summoner"),
    get(request, "/riotclient/region-locale"),
  ]);
  return mapAccount(summoner, locale);
}

/** The account file the bridge keeps; anything that isn't one is ignored. */
export function parseSavedAccount(text: string): LolAccount | null {
  try {
    const value = JSON.parse(text) as unknown;
    if (!isRaw(value)) return null;
    return mapAccount(value, { region: value.region });
  } catch {
    return null;
  }
}

export async function readRunePages(request: LcuRequest): Promise<LolRunePage[]> {
  return mapRunePages(await get(request, "/lol-perks/v1/pages"));
}
