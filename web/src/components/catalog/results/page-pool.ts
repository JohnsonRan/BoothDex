// Async recommendation pool rebase loaded on demand when the server pool changes mid-browse.
import type { ItemResponse, SearchResponse } from "@/lib/api-types";
import type { Page as ResultPage } from "@/lib/result-pages";

/** Replaces loaded pages from `fresh` after the recommendation pool changed, dropping pages past `totalPages`. */
export function withRebased<T>(
  pages: ResultPage<T>[],
  fresh: Map<number, T[]>,
  totalPages: number,
): ResultPage<T>[] {
  const max = Math.max(1, totalPages);
  const seen = new Set<number>();
  const next: ResultPage<T>[] = [];
  for (const q of pages) {
    if (q.n > max) continue;
    seen.add(q.n);
    const items = fresh.get(q.n);
    next.push(
      items
        ? { n: q.n, tiles: items, gradual: true }
        : q.tiles.length
          ? { n: q.n, tiles: [] }
          : { ...q },
    );
  }
  for (const [n, items] of fresh) {
    if (n <= max && !seen.has(n)) next.push({ n, tiles: items, gradual: true });
  }
  next.sort((a, b) => a.n - b.n);
  return next.length ? next : [{ n: 1, tiles: fresh.get(1) ?? [] }];
}

export type RebaseResult = {
  kind: "rebased";
  pages: Map<number, ItemResponse[]>;
  version: number | undefined;
  totalPages: number;
  count: number;
};

const emptyRebase = (): RebaseResult => ({
  kind: "rebased",
  pages: new Map(),
  version: undefined,
  totalPages: 0,
  count: 0,
});

/** Re-reads `requestedPage` plus every visible loaded page so cross-page boundaries match a single pool version. */
export async function fetchRebased<T>(
  curPages: ResultPage<T>[],
  requestedPage: number,
  firstRes: SearchResponse,
  fetchPage: (n: number) => Promise<SearchResponse>,
): Promise<RebaseResult> {
  if (firstRes.count === 0) return emptyRebase();
  let targetVer = firstRes.recommendationVersion;
  let totalPages = firstRes.totalPages;
  let count = firstRes.count;
  const loaded = new Map<
    number,
    { ver: number | undefined; items: ItemResponse[] }
  >();
  if (requestedPage <= Math.max(1, totalPages)) {
    loaded.set(requestedPage, {
      ver: firstRes.recommendationVersion,
      items: firstRes.items,
    });
  }
  const need = new Set<number>([requestedPage]);
  for (const q of curPages) {
    if (q.tiles.length > 0 && !q.heights) need.add(q.n);
  }
  for (let attempt = 0; attempt < 2; attempt++) {
    const maxPage = Math.max(1, totalPages);
    const stale = [...need].filter(
      (n) =>
        n <= maxPage && (!loaded.has(n) || loaded.get(n)?.ver !== targetVer),
    );
    if (!stale.length) break;
    const fetched = await Promise.all(
      stale.map(async (n) => [n, await fetchPage(n)] as const),
    );
    for (const [n, res] of fetched) {
      if (res.count === 0) return emptyRebase();
      loaded.set(n, { ver: res.recommendationVersion, items: res.items });
      const v = res.recommendationVersion;
      if (v !== undefined && (targetVer === undefined || v > targetVer)) {
        targetVer = v;
        totalPages = res.totalPages;
        count = res.count;
      } else if (v === targetVer) {
        totalPages = res.totalPages;
        count = res.count;
      }
    }
  }
  const maxPage = Math.max(1, totalPages);
  const pages = new Map<number, ItemResponse[]>();
  for (const n of need) {
    if (n > maxPage) continue;
    const entry = loaded.get(n);
    if (!entry || entry.ver !== targetVer) throw new Error("pool changed");
    pages.set(n, entry.items);
  }
  return { kind: "rebased", pages, version: targetVer, totalPages, count };
}
