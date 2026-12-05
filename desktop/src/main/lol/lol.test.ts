import { describe, expect, test } from "vitest";
import { parseCommand } from "./commands";
import { parseInstallPath, parseLockfile } from "./lcu";
import { mapAccount, mapChampSelect, mapRecommended, parseSavedAccount } from "./lolState";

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

describe("account", () => {
  test("reads the Riot ID and the region as stats sites write it", () => {
    expect(mapAccount({ gameName: "Iago", tagLine: "SNP", puuid: "x" }, { region: "BR", locale: "pt_BR" })).toEqual({
      gameName: "Iago",
      tagLine: "SNP",
      region: "br",
    });
  });

  test("waits for a Riot ID, and assumes Brazil without a region", () => {
    expect(mapAccount({ gameName: "", tagLine: "" }, null)).toBeNull();
    expect(mapAccount(null, null)).toBeNull();
    expect(mapAccount({ gameName: "Iago", tagLine: "SNP" }, null)?.region).toBe("br");
  });

  test("keeps only a saved file that holds an account", () => {
    expect(parseSavedAccount('{"gameName":"Iago","tagLine":"SNP","region":"euw"}')).toEqual({
      gameName: "Iago",
      tagLine: "SNP",
      region: "euw",
    });
    expect(parseSavedAccount("{}")).toBeNull();
    expect(parseSavedAccount("not json")).toBeNull();
  });
});
