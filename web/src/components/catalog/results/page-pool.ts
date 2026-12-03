// Async recommendation pool rebase loaded on demand when the server pool changes mid-browse.
import type { ItemResponse, SearchResponse } from "@/lib/api-types";
import type { Page as ResultPage } from "@/lib/result-pages";

const MAX_FULL_REBASE_PAGES = 6;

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

/**
 * Re-reads `requestedPage` plus loaded pages (non-collapsed only past 6 pages) so borders share one pool version;
 * unread pages stay unread (lib/result-pages.ts withRebased).
 */
export async function fetchRebased<T>(
  drawn: ResultPage<T>[],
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
  const curPages = drawn.filter((q) => !q.unread);
  const need = new Set<number>([requestedPage]);
  const full = curPages.length <= MAX_FULL_REBASE_PAGES;
  for (const q of curPages) {
    if (full || !q.collapsed) need.add(q.n);
  }
  for (let attempt = 0; attempt < 2; attempt++) {
    const maxPage = Math.max(1, totalPages);
    if (![...need].some((n) => n <= maxPage)) need.add(1);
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
