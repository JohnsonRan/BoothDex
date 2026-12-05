import { expect, test } from "bun:test";
import {
  ABOVE,
  blockParts,
  isFar,
  type Kept,
  kidsOf,
  leadOf,
  type Page,
  pageAt,
  pageQuery,
  pageStarts,
  readSnapshot,
  restorePlan,
  resultsQuery,
  SNAPSHOT,
  type Snapshot,
  withAbove,
  withFilled,
  withNext,
  withPage,
  withRebased,
} from "./result-pages";

test("pageQuery leaves page 1 bare and keeps semantic=false only on later pages", () => {
  expect(pageQuery("", 1, true)).toBe("");
  expect(pageQuery("q=dress", 1, true)).toBe("q=dress");
  expect(pageQuery("q=dress", 3, false)).toBe("q=dress&page=3");
  expect(pageQuery("q=dress", 3, true)).toBe("q=dress&page=3&semantic=false");
  expect(pageQuery("", 2, false)).toBe("page=2");
});

test("withPage rewrites page and semantic, keeping the other pairs byte for byte and the item last", () => {
  expect(withPage("", 2, false)).toBe("?page=2");
  expect(withPage("?page=4&semantic=false", 1, true)).toBe("");
  expect(withPage("?tag=a&tag=b&page=2&semantic=false", 5, true)).toBe(
    "?tag=a&tag=b&page=5&semantic=false",
  );
  expect(withPage("?q=x&page=2&item=7", 3, false)).toBe("?q=x&page=3&item=7");
  expect(withPage("?item=7&q=x", 1, false)).toBe("?q=x&item=7");
});

test("resultsQuery keeps only the pairs that choose the results", () => {
  expect(resultsQuery("?tag=a&tag=b&page=2&semantic=false&item=7")).toBe(
    "tag=a&tag=b",
  );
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
  expect(kidsOf(p[0], 0, 4, 6)).toBe(2); // 1 full row (4) + tail (2)
  expect(kidsOf(p[1], 6, 4, 6)).toBe(2); // lead (2) + tail (2)
  expect(kidsOf(p[2], 10, 4, 6)).toBe(3); // live tiles
  expect(pageStarts(p, 4, 6)).toEqual({
    lead: 0,
    starts: [0, 2, 4, 7],
    offsets: [0, 6, 10],
  });
  expect(pageStarts(p, 6, 6)).toEqual({
    lead: 0,
    starts: [0, 1, 2, 5],
    offsets: [0, 6, 10],
  });
});

test("an unread page stands for a full page's cells, and a first page past 1 starts in its column of the whole set", () => {
  // at 5 columns, page 3 of 24 starts at result 48: column 3
  expect(leadOf(3, 24, 5)).toBe(3);
  expect(leadOf(3, 24, 6)).toBe(0);
  expect(leadOf(1, 24, 5)).toBe(0);
  const p: Page<T>[] = [
    { n: 2, tiles: [], unread: true },
    { n: 3, tiles: tiles(1, 2, 3) },
  ];
  // page 2 starts at result 24 (column 4): lead 4 cells, its 24 as 1 + 4 rows + 3, then page 3 from result 48
  expect(pageStarts(p, 5, 24)).toEqual({
    lead: 4,
    starts: [1, 4, 7],
    offsets: [4, 28],
  });
  // the same page 3 below its unread page 2 stands where it would below page 2's 24 tiles
  const read: Page<T>[] = [
    { n: 2, tiles: tiles(...Array.from({ length: 24 }, (_, i) => 100 + i)) },
    p[1],
  ];
  expect(pageStarts(read, 5, 24).offsets).toEqual([4, 28]);
});

test("withAbove puts at most ABOVE unread pages above the first page once, and none above page 1", () => {
  const p: Page<T>[] = [{ n: 3, tiles: tiles(1) }];
  const above = withAbove(p);
  expect(above).toEqual([
    { n: 1, tiles: [], unread: true },
    { n: 2, tiles: [], unread: true },
    p[0],
  ]);
  expect(withAbove(above)).toBe(above);
  const one: Page<T>[] = [{ n: 1, tiles: tiles(1) }];
  expect(withAbove(one)).toBe(one);
  const deep = withAbove<T>([{ n: ABOVE + 10, tiles: tiles(1) }]);
  expect(deep.length).toBe(ABOVE + 1);
  expect(deep[0].n).toBe(10);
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

test("withFilled puts an unread page's new tiles in its place, drops it when it only repeats, and ignores read pages", () => {
  const p: Page<T>[] = [
    { n: 1, tiles: [], unread: true },
    { n: 2, tiles: [], unread: true },
    { n: 3, tiles: tiles(5, 6) },
  ];
  expect(withFilled(p, 2, tiles(3, 4, 4, 5))).toEqual([
    p[0],
    { n: 2, tiles: tiles(3, 4) },
    p[2],
  ]);
  expect(withFilled(p, 2, tiles(5, 6))).toEqual([p[0], p[2]]);
  expect(withFilled(p, 3, tiles(1))).toBe(p);
  expect(withFilled(p, 4, tiles(1))).toBe(p);
});

test("withRebased makes the pages the fresh pool does not hold unread, up to its last page, so none leaves a hole", () => {
  const p: Page<T>[] = [
    { n: 1, tiles: [], unread: true },
    { n: 2, tiles: [], unread: true },
    { n: 3, tiles: tiles(5), collapsed: true },
    { n: 4, tiles: tiles(6) },
    { n: 9, tiles: tiles(9) },
  ];
  expect(
    withRebased(
      p,
      new Map([
        [2, tiles(7)],
        [4, tiles(8)],
      ]),
      5,
    ),
  ).toEqual([
    p[0],
    { n: 2, tiles: tiles(7) },
    { n: 3, tiles: [], unread: true },
    { n: 4, tiles: tiles(8) },
  ]);
});
