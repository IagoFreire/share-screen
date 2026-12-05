import { describe, expect, test } from "vitest";
import { parseCommand } from "./commands";
import { parseInstallPath, parseLockfile } from "./lcu";
import { mapChampSelect } from "./lolState";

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
