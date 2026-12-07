/**
 * The League of Legends module: what the Janja app on the PC (the "host") tells the phone
 * (the "remote") through the relay's /lol socket, and what the phone may ask for. Messages
 * are JSON in binary frames, like the other relay sockets.
 */

export interface LolRunePage {
  id: number;
  name: string;
  primaryStyleId: number;
  subStyleId: number;
  /** Keystone, 3 primary, 2 secondary and 3 stat shards, in that order. */
  selectedPerkIds: number[];
  current: boolean;
  /** Riot's preset pages can be selected but not changed. */
  editable: boolean;
}

export type LolActionType = "pick" | "ban";

export interface LolChampSelectAction {
  id: number;
  type: LolActionType;
  /** Hovered champion, 0 when none yet. */
  championId: number;
  /** False while it isn't this player's turn: the champion can only be shown, not locked. */
  inProgress: boolean;
}

/** One of the client's suggested setups for the chosen champion and lane (the "Recomendador"). */
export interface LolRecommendedPage {
  /** The client's own short description, e.g. "Escudo e cura e Mana". */
  label: string;
  primaryStyleId: number;
  subStyleId: number;
  /** Keystone, 3 primary, 2 secondary and 3 stat shards, like LolRunePage. */
  selectedPerkIds: number[];
  /** The two summoner spells that go with it. */
  spellIds: number[];
}

/**
 * ARAM and its variants (ARAM: Caos...): the game hands out champions, the bench in the
 * middle holds the ones given back, and a reroll trades yours for a random one.
 */
export interface LolAramSelect {
  /** The queue's name as the client writes it, e.g. "ARAM"; "" when unknown. */
  modeName: string;
  /** Champions on the bench, any of which you can swap yours for. */
  bench: number[];
  rerollsRemaining: number;
  /** False in modes without rerolls. */
  canReroll: boolean;
}

export interface LolChampSelect {
  timerPhase: string;
  secondsLeft: number;
  /** The action this player takes now (or next); null once there's nothing left to do. */
  myAction: LolChampSelectAction | null;
  myTeam: { championId: number; position: string; isMe: boolean }[];
  theirTeam: number[];
  bans: number[];
  /** Champions allowed for myAction, as the client reports them. */
  availableIds: number[];
  /** This player's two summoner spells; 0 for one not chosen. */
  mySpells: number[];
  /** Suggestions for the champion this player picked or is showing; empty before that. */
  recommended: LolRecommendedPage[];
  /** Present only in modes with a bench (ARAM); absent from apps before 0.16.0. */
  aram?: LolAramSelect;
}

export interface LolState {
  clientOpen: boolean;
  phase: string;
  autoAccept: boolean;
  readyCheck: { response: "None" | "Accepted" | "Declined" } | null;
  champSelect: LolChampSelect | null;
  runePages: LolRunePage[];
}

/** The Riot account logged in on the PC's League client. */
export interface LolAccount {
  gameName: string;
  tagLine: string;
  /** The client's region, lowercase, as stats sites write it in URLs: "br", "na", "euw"... */
  region: string;
  profileIconId: number;
  level: number;
}

/** One finished game, from this player's side, as the match history list draws it. */
export interface LolMatch {
  gameId: number;
  queueId: number;
  /** The game mode, e.g. "CLASSIC" or "ARAM", for queues the phone has no name for. */
  gameMode: string;
  /** When the game started, in ms since the epoch. */
  startedAt: number;
  durationSeconds: number;
  win: boolean;
  /** Ended by an early surrender ("remake"): neither a win nor a loss. */
  remake: boolean;
  championId: number;
  champLevel: number;
  spellIds: number[];
  keystoneId: number;
  subStyleId: number;
  kills: number;
  deaths: number;
  assists: number;
  /** Kills of this player's whole team, for the kill participation. */
  teamKills: number;
  /** Minions and monsters. */
  cs: number;
  /** The six item slots and the trinket; 0 for an empty slot. */
  items: number[];
  /** Champions of this player's team and of the other one. */
  allies: number[];
  enemies: number[];
}

export interface LolMatchHistory {
  account: LolAccount;
  matches: LolMatch[];
  /** When the PC last read it from the League client, in ms since the epoch. */
  updatedAt: number;
}

export interface LolRunePageDraft {
  /** Absent to create a new page. */
  id?: number;
  name: string;
  primaryStyleId: number;
  subStyleId: number;
  selectedPerkIds: number[];
}

export type LolCommand =
  | { kind: "accept" }
  | { kind: "decline" }
  | { kind: "set-auto-accept"; enabled: boolean }
  /** `lock` false only shows the champion to the team. */
  | { kind: "champ-action"; actionId: number; championId: number; lock: boolean }
  | { kind: "save-rune-page"; page: LolRunePageDraft }
  | { kind: "select-rune-page"; id: number }
  | { kind: "delete-rune-page"; id: number }
  | { kind: "set-spells"; spell1Id: number; spell2Id: number }
  /** ARAM: take a champion from the bench, giving yours back. */
  | { kind: "bench-swap"; championId: number }
  /** ARAM: trade your champion for a random one. */
  | { kind: "reroll" };

export type LolRole = "host" | "remote";

export type LolClientMessage =
  | { kind: "hello"; role: LolRole; session: string }
  | { kind: "command"; command: LolCommand }
  | { kind: "state"; state: LolState }
  | { kind: "history"; history: LolMatchHistory }
  | { kind: "error"; message: string };

export type LolServerMessage =
  | { kind: "unauthorized" }
  | { kind: "host"; online: boolean }
  | { kind: "state"; state: LolState }
  /** The match history of the account last logged in on the PC, even with the client closed now. */
  | { kind: "history"; history: LolMatchHistory }
  | { kind: "command"; command: LolCommand }
  | { kind: "error"; message: string };
