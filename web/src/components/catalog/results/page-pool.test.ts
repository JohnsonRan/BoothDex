import { expect, test } from "bun:test";
import type { ItemResponse, SearchResponse } from "@/lib/api-types";
import { withRebased } from "@/lib/result-pages";
import { fetchRebased } from "./page-pool";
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
  pageSize: 24,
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

test("rebases all loaded pages up to 6 pages when pool advances after favouriting", async () => {
  const v2Pool = Array.from({ length: 48 }, (_, i) => mkItem(i + 3));
  const curPages = [
    { n: 1, tiles: Array.from({ length: 24 }, (_, i) => ({ id: i + 2 })) },
  ];
  const fetched: number[] = [];

  const outcome = await fetchRebased(
    curPages,
    2,
    mkRes(v2Pool.slice(24, 48), 2, 2, 48, 2),
    async (n) => {
      fetched.push(n);
      return mkRes(v2Pool.slice((n - 1) * 24, n * 24), n, 2, 48, 2);
    },
  );

  expect(fetched).toEqual([1]);
  const rebased = withRebased(
    curPages,
    tilesMap(outcome.pages),
    outcome.totalPages,
  );
  const ids = rebased.flatMap((q) => q.tiles.map((t) => t.id));
  expect(ids.slice(22, 27)).toEqual([25, 26, 27, 28, 29]);
  expect(ids).toContain(26);
  expect(ids).not.toContain(2);
});

test("skips collapsed pages past 6 pages, which go unread to be read again, on visible rebase", async () => {
  const curPages = [
    { n: 1, tiles: [{ id: 1 }], collapsed: true },
    { n: 2, tiles: [{ id: 2 }], collapsed: true },
    { n: 3, tiles: [{ id: 3 }], collapsed: true },
    { n: 4, tiles: [{ id: 4 }], collapsed: true },
    { n: 5, tiles: [{ id: 5 }] },
    { n: 6, tiles: [{ id: 6 }] },
    { n: 7, tiles: [{ id: 7 }] },
  ];
  const fetched: number[] = [];
  const outcome = await fetchRebased(
    curPages,
    8,
    mkRes([mkItem(80)], 8, 9, 200, 2),
    async (n) => {
      fetched.push(n);
      return mkRes([mkItem(n * 10)], n, 9, 200, 2);
    },
  );

  expect(fetched).toEqual([5, 6, 7]);
  const rebased = withRebased(
    curPages,
    tilesMap(outcome.pages),
    outcome.totalPages,
  );
  expect(rebased).toEqual([
    { n: 1, tiles: [], unread: true },
    { n: 2, tiles: [], unread: true },
    { n: 3, tiles: [], unread: true },
    { n: 4, tiles: [], unread: true },
    { n: 5, tiles: [{ id: 50 }] },
    { n: 6, tiles: [{ id: 60 }] },
    { n: 7, tiles: [{ id: 70 }] },
    { n: 8, tiles: [{ id: 80 }] },
  ]);
});

test("retries stale pages once if pool advances mid-rebase so all pages share latest version", async () => {
  const curPages = [{ n: 1, tiles: [{ id: 10 }] }];
  const calls: string[] = [];

  const outcome = await fetchRebased(
    curPages,
    2,
    mkRes([mkItem(200)], 2, 2, 48, 2),
    async (n) => {
      calls.push(`p${n}#${calls.length}`);
      return mkRes([mkItem(n * 100 + 3)], n, 2, 47, 3);
    },
  );

  expect(calls).toEqual(["p1#0", "p2#1"]);
  expect(outcome.version).toBe(3);
  expect(outcome.pages.get(1)?.[0].id).toBe(103);
  expect(outcome.pages.get(2)?.[0].id).toBe(203);
});

test("drops pages past totalPages when pool shrinks on rebase", async () => {
  const curPages = [{ n: 1, tiles: [{ id: 2 }, { id: 3 }], collapsed: true }];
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
  expect(rebased).toEqual([{ n: 1, tiles: [{ id: 3 }], collapsed: true }]);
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

test("fetchRebased re-reads the pages read, not the unread ones above them", async () => {
  const asked: number[] = [];
  const res = (n: number) =>
    ({
      count: 100,
      totalPages: 9,
      recommendationVersion: 1,
      items: [{ id: n }],
    }) as unknown as SearchResponse;
  await fetchRebased(
    [
      { n: 1, tiles: [], unread: true },
      { n: 2, tiles: [], unread: true },
      { n: 3, tiles: [{ id: 3 }] },
    ],
    4,
    res(4),
    async (n) => {
      asked.push(n);
      return res(n);
    },
  );
  expect(asked).toEqual([3]);
});
