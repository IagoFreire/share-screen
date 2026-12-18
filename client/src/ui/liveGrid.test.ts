import { describe, expect, it } from "vitest";
import { GRID_GAP, MAX_LIVES, gridCells } from "./liveGrid.js";

describe("live grid", () => {
  it("always puts two lives side by side", () => {
    for (const [width, height] of [
      [1600, 600],
      [600, 1000],
    ] as const) {
      const cells = gridCells(width, height, 2);
      expect(cells[0]!.y).toBe(cells[1]!.y);
      expect(cells[0]!.x + cells[0]!.width).toBeLessThan(cells[1]!.x);
    }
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
