import { expect, test } from "bun:test";
import type { ItemResponse, SearchResponse } from "@/lib/api-types";
import { fetchRebased, withRebased } from "./page-pool";
import { item as baseItem } from "./results-grid.test";

const mkItem = (id: number): ItemResponse => ({
  ...baseItem,
  id,
  title: `Item ${id}`,
  price_jpy: id * 100,
});

const mkRes = (
  items: ItemResponse[],
  page: number,
  totalPages: number,
  count: number,
  ver?: number,
): SearchResponse => ({
  count,
  page,
  totalPages,
  pageSize: 100,
  sort: "price",
  dir: "asc",
  boothCounts: {},
  smartCounts: {},
  featureCounts: {},
  items,
  semantic: "off",
  recognized: [],
  trace: [],
  timing: { searchMs: 1, totalMs: 1 },
  widerCounts: [],
  typoTolerant: false,
  nameTypo: false,
  expandedWith: [],
  recommendation: ver ? "hybrid" : "empty",
  recommendationVersion: ver,
});

const tilesMap = (pages: Map<number, ItemResponse[]>) =>
  new Map(
    [...pages].map(([n, items]) => [n, items.map((i) => ({ id: i.id }))]),
  );

test("rebases visible page 1 and page 2 when pool advances after favouriting", async () => {
  // Items 2..126 before favourite 2 (page 1 = 2..101); after favourite 2, pool becomes 3..126 (total 124)
  const v2Pool = Array.from({ length: 124 }, (_, i) => mkItem(i + 3));
  const curPages = [
    { n: 1, tiles: Array.from({ length: 100 }, (_, i) => ({ id: i + 2 })) },
  ];
  const fetched: number[] = [];

  const outcome = await fetchRebased(
    curPages,
    2,
    mkRes(v2Pool.slice(100, 200), 2, 2, 124, 2),
    async (n) => {
      fetched.push(n);
      const slice = v2Pool.slice((n - 1) * 100, n * 100);
      return mkRes(slice, n, 2, 124, 2);
    },
  );

  expect(fetched).toEqual([1]);
  const rebased = withRebased(
    curPages,
    tilesMap(outcome.pages),
    outcome.totalPages,
  );
  const ids = rebased.flatMap((q) => q.tiles.map((t) => t.id));
  expect(ids.slice(96, 105)).toEqual([
    99, 100, 101, 102, 103, 104, 105, 106, 107,
  ]);
  expect(ids).toContain(102);
  expect(ids).not.toContain(2);
});

test("rebases partial SSR page 1 after favourite in one request without double-fetching", async () => {
  const v2Page1 = Array.from({ length: 100 }, (_, i) => mkItem(i + 3));
  const curPages = [
    {
      n: 1,
      tiles: Array.from({ length: 24 }, (_, i) => ({ id: i + 2 })),
      partial: true,
    },
  ];
  const fetched: number[] = [];

  const outcome = await fetchRebased(
    curPages,
    1,
    mkRes(v2Page1, 1, 2, 124, 2),
    async (n) => {
      fetched.push(n);
      return mkRes(v2Page1, n, 2, 124, 2);
    },
  );

  expect(fetched).toEqual([]);
  const rebased = withRebased(
    curPages,
    tilesMap(outcome.pages),
    outcome.totalPages,
  );
  expect(rebased[0].tiles.slice(0, 3).map((t) => t.id)).toEqual([3, 4, 5]);
  expect(rebased[0].partial).toBeUndefined();
});

test("retries stale pages once if pool advances mid-rebase so all pages share latest version", async () => {
  const curPages = [{ n: 1, tiles: [{ id: 10 }] }];
  const calls: string[] = [];

  const outcome = await fetchRebased(
    curPages,
    2,
    mkRes([mkItem(200)], 2, 2, 120, 2),
    async (n) => {
      calls.push(`p${n}#${calls.length}`);
      // While fetching page 1, pool advances to v3; loop then re-fetches page 2 at v3
      return mkRes([mkItem(n * 100 + 3)], n, 2, 119, 3);
    },
  );

  expect(calls).toEqual(["p1#0", "p2#1"]);
  expect(outcome.version).toBe(3);
  expect(outcome.pages.get(1)?.[0].id).toBe(103);
  expect(outcome.pages.get(2)?.[0].id).toBe(203);
});

test("drops pages past totalPages when pool shrinks on rebase", async () => {
  const curPages = [{ n: 1, tiles: [{ id: 2 }, { id: 3 }] }];
  const outcome = await fetchRebased(
    curPages,
    2,
    mkRes([], 2, 1, 1, 2),
    async () => mkRes([mkItem(3)], 1, 1, 1, 2),
  );

  expect([...outcome.pages.keys()]).toEqual([1]);
  const rebased = withRebased(
    curPages,
    tilesMap(outcome.pages),
    outcome.totalPages,
  );
  expect(rebased.map((q) => q.n)).toEqual([1]);
});

test("rejects instead of committing mixed versions when retries are exhausted", async () => {
  const curPages = [{ n: 1, tiles: [{ id: 1 }, { id: 2 }] }];
  const calls: string[] = [];

  await expect(
    fetchRebased(
      curPages,
      2,
      mkRes([mkItem(3), mkItem(4)], 2, 2, 4, 2),
      async (n) => {
        calls.push(`p${n}#${calls.length}`);
        if (n === 1) return mkRes([mkItem(3), mkItem(4)], 1, 2, 4, 3);
        return mkRes([mkItem(7), mkItem(8)], 2, 2, 4, 4);
      },
    ),
  ).rejects.toThrow("pool changed");
  expect(calls).toEqual(["p1#0", "p2#1"]);
});

test("terminates immediately with zero extra fetches when pool becomes empty", async () => {
  const curPages = [{ n: 1, tiles: [{ id: 2 }] }];
  const fetched: number[] = [];

  const outcome = await fetchRebased(
    curPages,
    2,
    mkRes([], 2, 1, 0, undefined),
    async (n) => {
      fetched.push(n);
      return mkRes([], n, 1, 0, undefined);
    },
  );

  expect(fetched).toEqual([]);
  expect(outcome.count).toBe(0);
  expect(outcome.totalPages).toBe(0);
  expect(outcome.pages.size).toBe(0);
});

test("terminates immediately if pool turns empty mid-rebase", async () => {
  const curPages = [{ n: 1, tiles: [{ id: 2 }] }];
  const fetched: number[] = [];

  const outcome = await fetchRebased(
    curPages,
    2,
    mkRes([mkItem(3)], 2, 2, 2, 2),
    async (n) => {
      fetched.push(n);
      return mkRes([], 1, 1, 0, undefined);
    },
  );

  expect(fetched).toEqual([1]);
  expect(outcome.count).toBe(0);
  expect(outcome.totalPages).toBe(0);
});

test("withRebased replaces visible pages, resets far tiles to unread boxes, and drops trimmed pages", () => {
  const p = [
    { n: 1, tiles: [] },
    { n: 2, tiles: [{ id: 10 }], heights: [300] },
    { n: 3, tiles: [{ id: 20 }], partial: true },
    { n: 4, tiles: [{ id: 30 }] },
  ];
  const fresh = new Map([
    [3, [{ id: 21 }, { id: 22 }]],
    [5, [{ id: 40 }]],
  ]);
  expect(withRebased(p, fresh, 3)).toEqual([
    { n: 1, tiles: [] },
    { n: 2, tiles: [] },
    { n: 3, tiles: [{ id: 21 }, { id: 22 }], gradual: true },
  ]);
});
