import { expect, test } from "bun:test";
import {
  blockParts,
  isFar,
  type Kept,
  kidsOf,
  type Page,
  pageAt,
  pageQuery,
  pageStarts,
  readSnapshot,
  restorePlan,
  resultsQuery,
  SNAPSHOT,
  type Snapshot,
  withNext,
  withPage,
  withPrev,
} from "./result-pages";

test("pageQuery leaves page 1 bare and keeps sem=0 only on later pages", () => {
  expect(pageQuery("", 1, true)).toBe("");
  expect(pageQuery("q=dress", 1, true)).toBe("q=dress");
  expect(pageQuery("q=dress", 3, false)).toBe("q=dress&page=3");
  expect(pageQuery("q=dress", 3, true)).toBe("q=dress&page=3&sem=0");
  expect(pageQuery("", 2, false)).toBe("page=2");
});

test("withPage rewrites page and sem, keeping the other pairs byte for byte and the item last", () => {
  expect(withPage("", 2, false)).toBe("?page=2");
  expect(withPage("?page=4&sem=0", 1, true)).toBe("");
  expect(withPage("?tags=a+b&page=2&sem=0", 5, true)).toBe(
    "?tags=a+b&page=5&sem=0",
  );
  expect(withPage("?q=x&page=2&item=7", 3, false)).toBe("?q=x&page=3&item=7");
  expect(withPage("?item=7&q=x", 1, false)).toBe("?q=x&item=7");
});

test("resultsQuery keeps only the pairs that choose the results", () => {
  expect(resultsQuery("?tags=a+b&page=2&sem=0&item=7")).toBe("tags=a+b");
  expect(resultsQuery("")).toBe("");
});

test("pageAt picks the last page starting above the line, the first when none does", () => {
  expect(pageAt([-3000, -200, 900], 450)).toBe(1);
  expect(pageAt([-3000, -200, 400], 450)).toBe(2);
  expect(pageAt([300], 450)).toBe(0);
  expect(pageAt([600], 450)).toBe(0);
});

test("isFar is true only beyond two screens of the viewport", () => {
  const h = 900;
  expect(isFar(-5000, -1801, h)).toBe(true);
  expect(isFar(-5000, -1799, h)).toBe(false);
  expect(isFar(2701, 9000, h)).toBe(true);
  expect(isFar(2699, 9000, h)).toBe(false);
});

const snap: Snapshot = { key: "q=x", page: 3, id: 42, top: 120 };

test("readSnapshot takes only this search's entry", () => {
  expect(readSnapshot({ [SNAPSHOT]: snap, __NA: true }, "q=x")).toEqual(snap);
  expect(readSnapshot({ [SNAPSHOT]: snap }, "q=y")).toBeNull();
  expect(readSnapshot(null, "q=x")).toBeNull();
  expect(readSnapshot({ __NA: true }, "q=x")).toBeNull();
  expect(readSnapshot({ [SNAPSHOT]: { ...snap, id: 0 } }, "q=x")).toBeNull();
});

test("restorePlan reuses recent pages laid out at this width when anchor page is present, else reads the anchor's page", () => {
  const kept: Kept<{ n: number }> = {
    key: "q=x",
    pages: [{ n: 2 }, { n: 3 }],
    width: 1200,
    at: 1_000,
  };
  expect(restorePlan(snap, kept, 1200, 2_000)).toEqual({
    pages: [{ n: 2 }, { n: 3 }],
  });
  expect(
    restorePlan(snap, { ...kept, pages: [{ n: 1 }] }, 1200, 2_000),
  ).toEqual({ page: 3 });
  expect(restorePlan(snap, kept, 800, 2_000)).toEqual({ page: 3 });
  expect(restorePlan(snap, kept, 1200, 1_000 + 6 * 60_000)).toEqual({
    page: 3,
  });
  expect(restorePlan(snap, { ...kept, key: "q=y" }, 1200, 2_000)).toEqual({
    page: 3,
  });
  expect(restorePlan(snap, undefined, 1200, 2_000)).toEqual({ page: 3 });
});

test("blockParts fills exact grid cells across any page size and column count", () => {
  expect(blockParts(0, 24, 6)).toEqual({ lead: 0, rows: 4, tail: 0 });
  expect(blockParts(0, 24, 5)).toEqual({ lead: 0, rows: 4, tail: 4 });
  expect(blockParts(24, 24, 5)).toEqual({ lead: 1, rows: 4, tail: 3 });
  expect(blockParts(2, 3, 8)).toEqual({ lead: 3, rows: 0, tail: 0 });
  expect(blockParts(0, 0, 4)).toEqual({ lead: 0, rows: 0, tail: 0 });
  for (const [start, count, cols] of [
    [0, 24, 2],
    [0, 24, 7],
    [24, 23, 7],
    [5, 11, 6],
  ]) {
    const { lead, rows, tail } = blockParts(start, count, cols);
    expect(lead + rows * cols + tail).toBe(count);
    expect((start + count) % cols).toBe(tail);
  }
});

type T = { id: number };
const tiles = (...ids: number[]): T[] => ids.map((id) => ({ id }));

test("kidsOf and pageStarts track live tile counts and 1–3 collapsed placeholder blocks", () => {
  const p: Page<T>[] = [
    { n: 1, tiles: tiles(1, 2, 3, 4, 5, 6), collapsed: true },
    { n: 2, tiles: tiles(7, 8, 9, 10), collapsed: true },
    { n: 3, tiles: tiles(11, 12, 13) },
  ];
  expect(kidsOf(p[0], 0, 4)).toBe(2); // 1 full row (4) + tail (2)
  expect(kidsOf(p[1], 6, 4)).toBe(2); // lead (2) + tail (2)
  expect(kidsOf(p[2], 10, 4)).toBe(3); // live tiles
  expect(pageStarts(p, 4)).toEqual({
    starts: [0, 2, 4, 7],
    offsets: [0, 6, 10],
  });
  expect(pageStarts(p, 6)).toEqual({
    starts: [0, 1, 2, 5],
    offsets: [0, 6, 10],
  });
});

test("withNext appends nextPage in order, deduplicates IDs, and skips empty duplicate-only pages", () => {
  const p: Page<T>[] = [{ n: 1, tiles: tiles(1, 2) }];
  expect(withNext(p, 2, tiles(2, 3, 3, 4))).toEqual([
    p[0],
    { n: 2, tiles: tiles(3, 4) },
  ]);
  const dupOnly = withNext(p, 2, tiles(1, 2));
  expect(dupOnly).toBe(p);
  expect(withNext(dupOnly, 3, tiles(5))).toEqual([
    p[0],
    { n: 3, tiles: tiles(5) },
  ]);
  expect(withNext(p, 1, tiles(3))).toBe(p);
});

test("withPrev prepends prevPage in order, deduplicates IDs, and skips empty duplicate-only pages", () => {
  const p: Page<T>[] = [{ n: 3, tiles: tiles(5, 6) }];
  expect(withPrev(p, 2, tiles(3, 4, 4, 5))).toEqual([
    { n: 2, tiles: tiles(3, 4) },
    p[0],
  ]);
  const dupOnly = withPrev(p, 2, tiles(5, 6));
  expect(dupOnly).toBe(p);
  expect(withPrev(dupOnly, 1, tiles(1))).toEqual([
    { n: 1, tiles: tiles(1) },
    p[0],
  ]);
  expect(withPrev(p, 3, tiles(1))).toBe(p);
  expect(withPrev(p, 0, tiles(1))).toBe(p);
});
