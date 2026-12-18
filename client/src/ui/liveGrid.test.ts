import { describe, expect, it } from "vitest";
import { GRID_GAP, MAX_LIVES, gridCells } from "./liveGrid.js";

describe("live grid", () => {
  it("puts two lives side by side on a wide player and stacked on a tall one", () => {
    const wide = gridCells(1600, 600, 2);
    expect(wide[0]!.y).toBe(wide[1]!.y);
    expect(wide[0]!.x + wide[0]!.width).toBeLessThan(wide[1]!.x);

    const tall = gridCells(600, 1000, 2);
    expect(tall[0]!.x).toBe(tall[1]!.x);
    expect(tall[0]!.y + tall[0]!.height).toBeLessThan(tall[1]!.y);
  });

  it("makes two rows of two for four lives", () => {
    const cells = gridCells(1600, 900, 4);
    expect(cells).toHaveLength(4);
    expect(cells[0]!.y).toBe(cells[1]!.y);
    expect(cells[2]!.y).toBeGreaterThan(cells[0]!.y + cells[0]!.height);
    expect(cells[0]!.width).toBe((1600 - GRID_GAP) / 2);
  });

  it("centers a short last row", () => {
    const cells = gridCells(1600, 900, 3);
    const last = cells[2]!;
    expect(last.y).toBeGreaterThan(cells[0]!.y);
    expect(last.x + last.width / 2).toBeCloseTo(800, 3);
  });

  it("keeps every tile inside the player", () => {
    for (let count = 1; count <= MAX_LIVES; count++) {
      for (const cell of gridCells(1000, 700, count)) {
        expect(cell.x).toBeGreaterThanOrEqual(-0.01);
        expect(cell.y).toBeGreaterThanOrEqual(-0.01);
        expect(cell.x + cell.width).toBeLessThanOrEqual(1000.01);
        expect(cell.y + cell.height).toBeLessThanOrEqual(700.01);
      }
    }
  });

  it("has nothing to place without lives", () => {
    expect(gridCells(800, 600, 0)).toEqual([]);
  });
});
