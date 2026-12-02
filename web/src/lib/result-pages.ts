// The results' page state outside React (components/catalog/results/result-pages.tsx): the address of a results page,
// which page is in view, which pages are far enough to collapse into placeholder blocks, where Back or a reload
// returns to, and the list of pages as the grid draws it.

import type { Settings } from "./settings-core";

/** Pages further than this many screens from the viewport collapse into placeholder blocks; the next page loads this far ahead. */
export const SCREENS = 2;
/** Loaded pages kept for a return to the results this long, before they are read again. */
const KEPT_MS = 5 * 60_000;

/** The settings a tile's text and price are drawn in (catalog/results/item-tile.tsx tileOf): tiles drawn in others are read again. */
export const drawnWith = (s: Settings) => `${s.ui} ${s.content} ${s.currency}`;

/**
 * `base` (a query without `page`, `sem` or `item`) for results page `page`: page 1 has no `page`, and later pages
 * carry `sem=0` when the first page went without meaning-based matches, so they come from the same result set.
 */
export function pageQuery(base: string, page: number, noSemantic: boolean) {
  return [
    base,
    page > 1 ? `page=${page}` : "",
    page > 1 && noSemantic ? "sem=0" : "",
  ]
    .filter(Boolean)
    .join("&");
}

const pairs = (search: string) => search.slice(1).split("&").filter(Boolean);

/** The pairs of a search that choose the results, byte for byte: all but `page`, `sem` and `item`. */
export const resultsQuery = (search: string) =>
  pairs(search)
    .filter((p) => !/^(page|sem|item)=/.test(p))
    .join("&");

/**
 * The address bar's search for results page `page`. The other pairs are kept byte for byte (the catalogue's
 * lists use a literal "+"), and an open item's `item` stays last (components/item/item-data.ts).
 */
export function withPage(search: string, page: number, noSemantic: boolean) {
  const query = [
    pageQuery(resultsQuery(search), page, noSemantic),
    pairs(search).find((p) => p.startsWith("item=")),
  ]
    .filter(Boolean)
    .join("&");
  return query ? `?${query}` : "";
}

/** The index of the page in view: the last whose first child starts above `line`, given the starts in order. */
export const pageAt = (tops: number[], line: number) =>
  Math.max(
    0,
    tops.findLastIndex((top) => top <= line),
  );

/** A page spanning `top` to `bottom` (viewport px) is more than SCREENS screens of `height` from view. */
export const isFar = (top: number, bottom: number, height: number) =>
  bottom < -SCREENS * height || top > (1 + SCREENS) * height;

/** Where the reader was, kept in the history entry: the first tile below the filter band, its offset from the band's edge, and its page. */
export type Snapshot = { key: string; page: number; id: number; top: number };

export const SNAPSHOT = "boothdex-results";

export function readSnapshot(state: unknown, key: string): Snapshot | null {
  const s = (state as Record<string, Snapshot> | null)?.[SNAPSHOT];
  return s && s.key === key && s.page > 0 && s.id > 0 ? s : null;
}

/** The pages a reader left, for a return to the same results. */
export type Kept<P> = { key: string; pages: P[]; width: number; at: number };

/**
 * How to return to `snap`: the pages kept from the last visit when they are recent and laid out at this width,
 * else the anchor's page read again (the server's page when it is that one).
 */
export function restorePlan<P extends { n: number }>(
  snap: Snapshot,
  kept: Kept<P> | undefined,
  width: number,
  now: number,
): { pages: P[] } | { page: number } {
  if (
    kept &&
    kept.key === snap.key &&
    kept.width === width &&
    now - kept.at < KEPT_MS &&
    kept.pages.some((q) => q.n === snap.page)
  )
    return { pages: kept.pages };
  return { page: snap.page };
}

/**
 * The block spans a collapsed page of `count` tiles draws from cumulative tile index `startIndex` at `cols` columns:
 * `lead` cells closing the previous row, `rows` whole rows, and `tail` cells opening the next row.
 */
export function blockParts(startIndex: number, count: number, cols: number) {
  if (count <= 0) return { lead: 0, rows: 0, tail: 0 };
  const width = Math.max(1, cols);
  const col = startIndex % width;
  const lead = col === 0 ? 0 : Math.min(count, width - col);
  const rem = count - lead;
  return {
    lead,
    rows: Math.floor(rem / width),
    tail: rem % width,
  };
}

/** A loaded results page in the grid: its tiles, or collapsed into block placeholders while far from view. */
export type Page<T> = {
  n: number;
  tiles: T[];
  collapsed?: boolean;
};

/** The grid children a page draws at `cols` columns: all of its tiles, or 1–3 placeholder blocks when collapsed. */
export function kidsOf<T>(q: Page<T>, startIndex: number, cols: number) {
  if (!q.collapsed) return q.tiles.length;
  const { lead, rows, tail } = blockParts(startIndex, q.tiles.length, cols);
  return [lead, rows, tail].filter(Boolean).length;
}

/**
 * Returns `starts` (each page's first grid child index plus the end index) and `offsets` (each page's cumulative
 * tile start index) at `cols` columns.
 */
export function pageStarts<T>(pages: Page<T>[], cols: number) {
  const starts = [0];
  const offsets: number[] = [];
  let offset = 0;
  for (const q of pages) {
    offsets.push(offset);
    starts.push(starts[starts.length - 1] + kidsOf(q, offset, cols));
    offset += q.tiles.length;
  }
  return { starts, offsets };
}

/** `fresh` without the tiles already present across `pages` or repeated within it. */
function unseen<T extends { id: number }>(pages: Page<T>[], fresh: T[]) {
  const seen = new Set<number>();
  for (const q of pages) for (const t of q.tiles) seen.add(t.id);
  return fresh.filter((t) => {
    if (seen.has(t.id)) return false;
    seen.add(t.id);
    return true;
  });
}

/** Appends `nextPage` with tiles not already present across `pages`, ignoring empty leftovers. */
export function withNext<T extends { id: number }>(
  pages: Page<T>[],
  nextPage: number,
  fresh: T[],
): Page<T>[] {
  if ((pages.at(-1)?.n ?? 0) >= nextPage) return pages;
  const unique = unseen(pages, fresh);
  return unique.length ? [...pages, { n: nextPage, tiles: unique }] : pages;
}

/** Prepends `prevPage` with tiles not already present across `pages`, ignoring empty leftovers. */
export function withPrev<T extends { id: number }>(
  pages: Page<T>[],
  prevPage: number,
  fresh: T[],
): Page<T>[] {
  if (prevPage < 1 || (pages[0]?.n ?? Infinity) <= prevPage) return pages;
  const unique = unseen(pages, fresh);
  return unique.length ? [{ n: prevPage, tiles: unique }, ...pages] : pages;
}

/** Replaces loaded pages from `fresh` after the recommendation pool changed, preserving collapsed state. */
export function withRebased<T>(
  pages: Page<T>[],
  fresh: Map<number, T[]>,
  totalPages: number,
): Page<T>[] {
  const max = Math.max(1, totalPages);
  const collapsed = new Set(pages.filter((q) => q.collapsed).map((q) => q.n));
  const next: Page<T>[] = [];
  for (const [n, tiles] of fresh) {
    if (n <= max)
      next.push(
        collapsed.has(n) ? { n, tiles, collapsed: true } : { n, tiles },
      );
  }
  next.sort((a, b) => a.n - b.n);
  return next.length ? next : [{ n: 1, tiles: fresh.get(1) ?? [] }];
}
