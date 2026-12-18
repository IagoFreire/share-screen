/**
 * Where each live goes when several play at once (the Activity's grid; the Janja app's
 * desktop-rs/src/ui/lives.rs does the same): the column count that gives each 16:9
 * picture the most room, rows filled left to right, a short last row centered.
 */

/** Between the tiles, in CSS pixels. */
export const GRID_GAP = 8;

/** At most this many lives on screen together, the main one included. */
export const MAX_LIVES = 4;

export interface Cell {
  x: number;
  y: number;
  width: number;
  height: number;
}

function cellSize(width: number, height: number, count: number, columns: number): { width: number; height: number } {
  const rows = Math.ceil(count / columns);
  return {
    width: (width - GRID_GAP * (columns - 1)) / columns,
    height: (height - GRID_GAP * (rows - 1)) / rows,
  };
}

export function gridCells(width: number, height: number, count: number): Cell[] {
  if (count <= 0) return [];
  let columns = 1;
  let best = -Infinity;
  for (let candidate = 1; candidate <= count; candidate++) {
    const size = cellSize(width, height, count, candidate);
    const fit = Math.min(size.width / 16, size.height / 9);
    if (fit > best) {
      best = fit;
      columns = candidate;
    }
  }
  const size = cellSize(width, height, count, columns);
  return Array.from({ length: count }, (_, index) => {
    const row = Math.floor(index / columns);
    const column = index % columns;
    const inRow = Math.min(count - row * columns, columns);
    const rowWidth = inRow * size.width + GRID_GAP * (inRow - 1);
    const left = (width - rowWidth) / 2;
    return {
      x: left + column * (size.width + GRID_GAP),
      y: row * (size.height + GRID_GAP),
      width: size.width,
      height: size.height,
    };
  });
}
