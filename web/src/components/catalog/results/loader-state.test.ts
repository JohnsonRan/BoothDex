import { expect, test } from "bun:test";
import type { Tile } from "./item-tile";
import { type LoaderState, reducer } from "./loader-state";

const tiles = (...ids: number[]) => ids.map((id) => ({ id }) as Tile);
const state = (pages: number[], last = pages.at(-1) ?? 1): LoaderState => ({
  pages: pages.map((n) => ({ n, tiles: tiles(n * 10) })),
  failed: [],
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

test("a rebase from a read above leaves unread, to read again, the pages its snapshot lacked", () => {
  // the read of page 2 snapshotted [3, 4]; a forward read committed page 5 before the rebase landed
  const cur = reducer(state([3, 4, 5]), { type: "above" });
  const next = reducer(cur, rebase(2, [2, 3, 4]));
  expect(next.pages.map((q) => [q.n, !!q.unread])).toEqual([
    [1, true],
    [2, false],
    [3, false],
    [4, false],
    [5, true],
  ]);
  expect(next.lastRequestedPage).toBe(5);
  expect(next.status).toBe("idle");
});

test("a rebase from a forward read moves the last page read to the one requested", () => {
  const next = reducer(state([3, 4]), rebase(5, [3, 4, 5]));
  expect(next.lastRequestedPage).toBe(5);
  expect(next.status).toBe("idle");
});

test("the pages above go in unread once, and an unread page read fills its place and leaves the forward read alone", () => {
  const cur = reducer(state([3]), { type: "above" });
  expect(cur.pages.map((q) => [q.n, !!q.unread])).toEqual([
    [1, true],
    [2, true],
    [3, false],
  ]);
  expect(reducer(cur, { type: "above" }).pages).toBe(cur.pages);
  const next = reducer(cur, {
    type: "fill",
    n: 2,
    fresh: tiles(20, 30),
    totalPages: 9,
    count: 216,
  });
  expect(next.pages[1]).toEqual({ n: 2, tiles: tiles(20) });
  expect(next.status).toBe("loading");
  expect(next.lastRequestedPage).toBe(3);
});

test("marking a page failed and back leaves the pages as they are, so the anchor a read took with them stays", () => {
  const cur = reducer(state([3]), { type: "above" });
  const failed = reducer(cur, { type: "failed", n: 2, failed: true });
  expect(failed.pages).toBe(cur.pages);
  expect(failed.failed).toEqual([2]);
  const retried = reducer(failed, { type: "failed", n: 2, failed: false });
  expect(retried.pages).toBe(cur.pages);
  expect(retried.failed).toEqual([]);
});
