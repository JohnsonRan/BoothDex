// The results' page state outside React (components/catalog/results/result-pages.tsx): the address of a results page,
// which page is in view, which pages are far enough to collapse into placeholder blocks, where Back or a reload
// returns to, the pages above a start past page 1, and the list of pages as the grid draws it.

import type { Settings } from "./settings-core";

/** Pages further than this many screens from the viewport collapse into placeholder blocks; the next page loads this far ahead. */
export const SCREENS = 2;
/**
 * A start past page 1 puts at most this many unread pages above it: at 24 results a page, the 3,840 results before
 * it, about the 4,000 that 40 pages of 100 put there before PR #111.
 */
export const ABOVE = 160;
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

/**
 * A results page in the grid: its tiles, or collapsed into block placeholders while far from view. An unread page
 * (one of those above a start past page 1) holds no tiles yet and draws the blocks of a full page's cells, so the
 * pages below it stand where they stood when the reader scrolled down to them; it is read as it comes near view.
 */
export type Page<T> = {
  n: number;
  tiles: T[];
  collapsed?: boolean;
  unread?: boolean;
};

/** The tiles a page stands for: its own, or a full page's while unread. */
const sizeOf = <T>(q: Page<T>, pageSize: number) =>
  q.unread ? pageSize : q.tiles.length;

/** The empty cells before the first page drawn, page `n`, so its first tile stands in its column of the whole set. */
export const leadOf = (n: number, pageSize: number, cols: number) =>
  ((n - 1) * pageSize) % Math.max(1, cols);

/**
 * The grid children a page draws at `cols` columns from cumulative tile index `startIndex`: all of its tiles, or
 * 1–3 placeholder blocks while collapsed or unread.
 */
export function kidsOf<T>(
  q: Page<T>,
  startIndex: number,
  cols: number,
  pageSize: number,
) {
  if (!q.collapsed && !q.unread) return q.tiles.length;
  const { lead, rows, tail } = blockParts(
    startIndex,
    sizeOf(q, pageSize),
    cols,
  );
  return [lead, rows, tail].filter(Boolean).length;
}

/**
 * Returns `lead` (the empty cells before the first page, leadOf), `starts` (each page's first grid child index,
 * after the one child holding the lead when there is one, plus the end index) and `offsets` (each page's cumulative
 * tile start index, the lead counted) at `cols` columns.
 */
export function pageStarts<T>(
  pages: Page<T>[],
  cols: number,
  pageSize: number,
) {
  const lead = leadOf(pages[0]?.n ?? 1, pageSize, cols);
  const starts = [lead > 0 ? 1 : 0];
  const offsets: number[] = [];
  let offset = lead;
  for (const q of pages) {
    offsets.push(offset);
    starts.push(starts[starts.length - 1] + kidsOf(q, offset, cols, pageSize));
    offset += sizeOf(q, pageSize);
  }
  return { lead, starts, offsets };
}

/**
 * The pages before the first of `pages`, at most ABOVE of them, put above it unread; `pages` as they are once the
 * first is unread or page 1, so run twice (React Strict Mode runs a mount effect twice in development) they go up once.
 */
export function withAbove<T>(pages: Page<T>[]): Page<T>[] {
  const first = pages[0];
  if (!first || first.unread || first.n <= 1) return pages;
  const from = Math.max(1, first.n - ABOVE);
  const above = Array.from(
    { length: first.n - from },
    (_, i): Page<T> => ({ n: from + i, tiles: [], unread: true }),
  );
  return [...above, ...pages];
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

/** Unread page `n` read: its tiles not already present across `pages` take its place; with none left, it goes. */
export function withFilled<T extends { id: number }>(
  pages: Page<T>[],
  n: number,
  fresh: T[],
): Page<T>[] {
  const j = pages.findIndex((q) => q.n === n && q.unread);
  if (j < 0) return pages;
  const unique = unseen(pages, fresh);
  return unique.length
    ? pages.with(j, { n, tiles: unique })
    : pages.toSpliced(j, 1);
}

/**
 * Replaces loaded pages from `fresh` after the recommendation pool changed, preserving collapsed state; a page
 * `fresh` does not hold (unread, or collapsed and not read again) is unread, read again as it comes near view.
 */
export function withRebased<T>(
  pages: Page<T>[],
  fresh: Map<number, T[]>,
  totalPages: number,
): Page<T>[] {
  const max = Math.max(1, totalPages);
  const collapsed = new Set(pages.filter((q) => q.collapsed).map((q) => q.n));
  const next = pages
    .filter((q) => q.n <= max && !fresh.has(q.n))
    .map((q): Page<T> => ({ n: q.n, tiles: [], unread: true }));
  for (const [n, tiles] of fresh) {
    if (n <= max)
      next.push(
        collapsed.has(n) ? { n, tiles, collapsed: true } : { n, tiles },
      );
  }
  next.sort((a, b) => a.n - b.n);
  return next.length ? next : [{ n: 1, tiles: fresh.get(1) ?? [] }];
}
