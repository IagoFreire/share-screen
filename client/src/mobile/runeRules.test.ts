import { describe, expect, test } from "vitest";
import { chooseSecondary, perkIds, type RuneDraft } from "./runeRules.js";

describe("rune rules", () => {
  test("keeps two secondary runes from different rows", () => {
    const two = chooseSecondary(chooseSecondary([], 1, 11), 2, 21);

    expect(chooseSecondary(two, 2, 22)).toEqual([{ row: 1, id: 11 }, { row: 2, id: 22 }]);
    expect(chooseSecondary(two, 3, 31)).toEqual([{ row: 2, id: 21 }, { row: 3, id: 31 }]);
  });

  test("returns the nine ids only for a complete page", () => {
    const draft: RuneDraft = {
      name: "x",
      styleId: 1,
      subStyleId: 2,
      primary: [1, 2, 3, 4],
      secondary: [{ row: 3, id: 6 }, { row: 1, id: 5 }],
      shards: [7, 8, 9],
    };

    expect(perkIds(draft)).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9]);
    expect(perkIds({ ...draft, shards: [7, 0, 9] })).toBeNull();
  });
});
