import { expect, test } from "bun:test";
import type { Tile } from "./item-tile";
import { type LoaderState, reducer } from "./loader-state";

const tiles = (...ids: number[]) => ids.map((id) => ({ id }) as Tile);
const state = (pages: number[], last = pages.at(-1) ?? 1): LoaderState => ({
  pages: pages.map((n) => ({ n, tiles: tiles(n * 10) })),
  firstRequestedPage: pages[0],
  lastRequestedPage: last,
  meta: { total: 9, count: 216 },
  status: "loading",
});
const rebase = (requested: number, pages: number[]) =>
  ({
    type: "rebase",
    tiles: new Map(pages.map((n) => [n, tiles(n * 10 + 1)])),
    totalPages: 9,
    count: 216,
    requested,
  }) as const;

test("a rebase from a read above re-reads forward the pages its snapshot lacked", () => {
  // the pull's read snapshotted [3, 4]; a forward read committed page 5 before the rebase landed
  const next = reducer(state([3, 4, 5]), rebase(2, [2, 3, 4]));
  expect(next.pages.map((q) => q.n)).toEqual([2, 3, 4]);
  expect(next.firstRequestedPage).toBe(2);
  expect(next.lastRequestedPage).toBe(4);
  expect(next.status).toBe("idle");
});

test("a rebase from a forward read moves the last page read to the one requested", () => {
  const next = reducer(state([3, 4]), rebase(5, [3, 4, 5]));
  expect(next.lastRequestedPage).toBe(5);
  expect(next.firstRequestedPage).toBe(3);
  expect(next.status).toBe("idle");
});

test("a page above that only repeats loaded tiles moves the first page read and keeps the pages", () => {
  const cur = state([3]);
  const next = reducer(cur, {
    type: "prepend",
    prevPage: 2,
    fresh: tiles(30),
    totalPages: 9,
    count: 216,
  });
  expect(next.pages).toBe(cur.pages);
  expect(next.firstRequestedPage).toBe(2);
  expect(next.status).toBe("loading");
});
