import { describe, expect, test } from "vitest";
import { parseCommand } from "./commands";
import { parseInstallPath, parseLockfile } from "./lcu";
import { mapChampSelect, mapRecommended } from "./lolState";
import type { LcuRequest } from "./lcu";
import { FULL_READ_ATTEMPTS, mapAccount, mapGame, parseSavedHistory, readMatchHistory } from "./matchHistory";

describe("lockfile", () => {
  test("reads port and password", () => {
    expect(parseLockfile("LeagueClient:100:54321:secret:https")).toEqual({ port: 54321, password: "secret" });
  });

  test("rejects anything else", () => {
    expect(parseLockfile("garbage")).toBeNull();
  });

  test("reads the install folder Riot records", () => {
    expect(parseInstallPath('a: 1\nproduct_install_full_path: "D:/Riot Games/League of Legends"\n')).toBe(
      "D:/Riot Games/League of Legends",
    );
  });
});

describe("parseCommand", () => {
  test("accepts two different summoner spells and nothing else", () => {
    expect(parseCommand({ kind: "set-spells", spell1Id: 4, spell2Id: 14 })).toEqual({ kind: "set-spells", spell1Id: 4, spell2Id: 14 });
    expect(parseCommand({ kind: "set-spells", spell1Id: 4, spell2Id: 4 })).toBeNull();
    expect(parseCommand({ kind: "set-spells", spell1Id: 4, spell2Id: "14" })).toBeNull();
  });

  test("refuses an id that could change the request path", () => {
    expect(parseCommand({ kind: "delete-rune-page", id: "1/../x" })).toBeNull();
    expect(parseCommand({ kind: "champ-action", actionId: -1, championId: 1, lock: true })).toBeNull();
    expect(parseCommand({ kind: "request", path: "/lol-store/v1" })).toBeNull();
  });

  test("keeps only the known fields of a rune page", () => {
    const page = { name: " x ", primaryStyleId: 1, subStyleId: 2, selectedPerkIds: [1, 2, 3, 4, 5, 6, 7, 8, 9] };

    expect(parseCommand({ kind: "save-rune-page", page: { ...page, extra: true } })).toEqual({
      kind: "save-rune-page",
      page: { ...page, name: "x", id: undefined },
    });
  });
});

describe("mapChampSelect", () => {
  test("offers the current ban without champions already banned", () => {
    const session = {
      localPlayerCellId: 0,
      timer: { phase: "BAN_PICK", adjustedTimeLeftInPhase: 25_500 },
      myTeam: [{ cellId: 0, championId: 0, assignedPosition: "middle" }],
      theirTeam: [],
      actions: [
        [{ id: 1, actorCellId: 5, type: "ban", completed: true, championId: 10 }],
        [{ id: 2, actorCellId: 0, type: "ban", completed: false, isInProgress: true, championId: 0 }],
        [{ id: 3, actorCellId: 0, type: "pick", completed: false, isInProgress: false, championId: 0 }],
      ],
    };

    const result = mapChampSelect(session, [20], [10, 11]);

    expect(result?.myAction).toEqual({ id: 2, type: "ban", championId: 0, inProgress: true });
    expect(result?.availableIds).toEqual([11]);
    expect(result?.secondsLeft).toBe(25);
  });
});

describe("ARAM", () => {
  test("reads the bench and rerolls, with the queue's name", () => {
    const session = {
      localPlayerCellId: 1,
      benchEnabled: true,
      benchChampions: [{ championId: 22, isPriority: false }, { championId: 51 }],
      rerollsRemaining: 2,
      allowRerolling: true,
      myTeam: [
        { cellId: 0, championId: 17 },
        { cellId: 1, championId: 103 },
      ],
      theirTeam: [{ championId: 0 }],
      actions: [],
    };

    const result = mapChampSelect(session, [], [], "ARAM: Caos");

    expect(result?.aram).toEqual({ modeName: "ARAM: Caos", bench: [22, 51], rerollsRemaining: 2, canReroll: true });
    expect(result?.myAction).toBeNull();
    expect(result?.myTeam[1]).toEqual({ championId: 103, position: "", isMe: true });
  });

  test("reads the older bench list and leaves draft modes without one", () => {
    const base = { localPlayerCellId: 0, myTeam: [{ cellId: 0 }], theirTeam: [], actions: [] };
    expect(mapChampSelect({ ...base, benchEnabled: true, benchChampionIds: [7, 0] }, [], [])?.aram?.bench).toEqual([7]);
    expect(mapChampSelect(base, [], [])?.aram).toBeUndefined();
  });

  test("accepts a bench swap and a reroll, nothing malformed", () => {
    expect(parseCommand({ kind: "bench-swap", championId: 22 })).toEqual({ kind: "bench-swap", championId: 22 });
    expect(parseCommand({ kind: "bench-swap", championId: "22/../x" })).toBeNull();
    expect(parseCommand({ kind: "bench-swap", championId: 0 })).toBeNull();
    expect(parseCommand({ kind: "reroll", extra: 1 })).toEqual({ kind: "reroll" });
  });
});

describe("recommended pages", () => {
  const perks = [8112, 8139, 8138, 8135, 8226, 8210, 5008, 5008, 5011].map((id) => ({ id }));

  test("keeps complete suggestions with their spells and label", () => {
    const pages = mapRecommended([
      {
        keystone: { id: 8112, recommendationDescriptor: "Dano explosivo" },
        perks,
        primaryPerkStyleId: 8100,
        secondaryPerkStyleId: 8200,
        summonerSpellIds: [4, 14],
      },
      { keystone: {}, perks: perks.slice(0, 6), primaryPerkStyleId: 8100, secondaryPerkStyleId: 8200 },
    ]);

    expect(pages).toEqual([
      {
        label: "Dano explosivo",
        primaryStyleId: 8100,
        subStyleId: 8200,
        selectedPerkIds: perks.map((perk) => perk.id),
        spellIds: [4, 14],
      },
    ]);
  });

  test("reads this player's summoner spells from the draft", () => {
    const result = mapChampSelect(
      { localPlayerCellId: 1, myTeam: [{ cellId: 1, championId: 103, spell1Id: 4, spell2Id: 14 }], theirTeam: [], actions: [] },
      [],
      [],
    );

    expect(result?.mySpells).toEqual([4, 14]);
  });
});

describe("match history", () => {
  const player = (id: number, teamId: number, championId: number, kills: number) => ({
    participantId: id,
    teamId,
    championId,
    spell1Id: 4,
    spell2Id: 14,
    stats: {
      win: teamId === 100,
      kills,
      deaths: 2,
      assists: 5,
      champLevel: 15,
      totalMinionsKilled: 150,
      neutralMinionsKilled: 12,
      perk0: 8112,
      perkSubStyle: 8200,
      item0: 3020,
      item6: 3340,
    },
  });
  const fullGame = {
    gameId: 77,
    queueId: 420,
    gameMode: "CLASSIC",
    gameCreation: 1_700_000_000_000,
    gameDuration: 1800,
    participants: [player(1, 100, 103, 6), player(2, 100, 64, 4), player(3, 200, 238, 9)],
    participantIdentities: [
      { participantId: 1, player: { puuid: "other" } },
      { participantId: 2, player: { puuid: "me" } },
      { participantId: 3, player: { puuid: "enemy" } },
    ],
  };

  test("reads a full game from this player's side", () => {
    const match = mapGame(fullGame, "me");

    expect(match).toMatchObject({
      gameId: 77,
      queueId: 420,
      win: true,
      remake: false,
      championId: 64,
      kills: 4,
      teamKills: 10,
      cs: 162,
      keystoneId: 8112,
      subStyleId: 8200,
      spellIds: [4, 14],
      allies: [103, 64],
      enemies: [238],
    });
    expect(match?.items).toEqual([3020, 0, 0, 0, 0, 0, 3340]);
  });

  test("reads the list's game, which holds only this player", () => {
    const listed = { ...fullGame, participants: [player(1, 200, 238, 3)], participantIdentities: [] };

    expect(mapGame(listed, "me")).toMatchObject({ championId: 238, win: false, teamKills: 3, enemies: [] });
  });

  test("finds nothing for a player not in the game", () => {
    expect(mapGame(fullGame, "stranger")).toBeNull();
    expect(mapGame(null, "me")).toBeNull();
  });

  test("reads the Riot ID and the region as stats sites write it", () => {
    expect(mapAccount({ gameName: "Iago", tagLine: "SNP", profileIconId: 7, summonerLevel: 300 }, { region: "BR" })).toEqual({
      gameName: "Iago",
      tagLine: "SNP",
      region: "br",
      profileIconId: 7,
      level: 300,
    });
    expect(mapAccount({ gameName: "", tagLine: "" }, null)).toBeNull();
    expect(mapAccount({ gameName: "Iago", tagLine: "SNP" }, null)?.region).toBe("br");
  });

  test("keeps only a saved file that holds a history", () => {
    const saved = parseSavedHistory(
      '{"account":{"gameName":"Iago","tagLine":"SNP","region":"euw","profileIconId":1,"level":30},"matches":[],"updatedAt":5}',
    );
    expect(saved?.account).toEqual({ gameName: "Iago", tagLine: "SNP", region: "euw", profileIconId: 1, level: 30 });
    expect(parseSavedHistory('{"account":{},"matches":[]}')).toBeNull();
    expect(parseSavedHistory("not json")).toBeNull();
  });
});

describe("readMatchHistory retries", () => {
  const listGame = {
    gameId: 7,
    gameCreation: 1,
    participantIdentities: [{ participantId: 1, player: { puuid: "p1" } }],
    participants: [{ participantId: 1, championId: 10, teamId: 100, stats: { win: true } }],
  };
  const calls: string[] = [];
  const request: LcuRequest = async (_method, apiPath) => {
    calls.push(apiPath);
    if (apiPath === "/lol-summoner/v1/current-summoner")
      return { status: 200, body: { gameName: "A", tagLine: "BR1", puuid: "p1" } };
    if (apiPath === "/riotclient/region-locale") return { status: 200, body: { region: "BR" } };
    if (apiPath.includes("/matches?")) return { status: 200, body: { games: { games: [listGame] } } };
    return { status: 404, body: null }; // the game's own page always fails
  };

  test("stops asking for a game page that keeps failing", async () => {
    const cache = new Map();
    const failures = new Map<string, number>();
    for (let i = 0; i < FULL_READ_ATTEMPTS + 2; i++) await readMatchHistory(request, cache, 0, failures);
    expect(calls.filter((path) => path === "/lol-match-history/v1/games/7")).toHaveLength(FULL_READ_ATTEMPTS);
    expect(cache.get("p1:7")?.championId).toBe(10);
  });
});
