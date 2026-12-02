// The results' reads and the changes they bring (result-pages.tsx): every change keeps the first tile in view
// where it is, one above the reader waits for scrolling to stop, and a page is read at the end or into its box. The
// rest of the server's page is drawn from what the server sent, or read when it sent only the first screen (a
// document load). The results' state outside React lives in one object of refs, made once.

import {
  type Dispatch,
  type SetStateAction,
  startTransition,
  useCallback,
} from "react";
import { covered } from "@/components/catalog/band/band-edge";
import { useUi } from "@/components/providers";
import { api } from "@/lib/api";
import type { SearchResponse } from "@/lib/api-types";
import { type Filters, searchQuery } from "@/lib/catalog";
import { columnCount } from "@/lib/grid";
import { anchorAt, firstBelow } from "@/lib/result-frame";
import {
  type Dir,
  pageStarts,
  type Page as ResultPage,
  withFailed,
  withInto,
  withNext,
  withRest,
} from "@/lib/result-pages";
import type { Rates, Settings } from "@/lib/settings-core";
import { type Tile, tileOf } from "./item-tile";
import type { ResultRefs } from "./use-result-place";

export type Page = ResultPage<Tile>;
export type { ResultRefs };

/** The index of the first of `kids[from, to)` reaching below `edge` (their bottoms ascend in grid order). */
export const firstInView = (
  kids: HTMLCollection,
  from: number,
  to: number,
  edge: number,
) => firstBelow(from, to, edge, (i) => kids[i].getBoundingClientRect().bottom);

export function usePageReads(
  r: ResultRefs,
  {
    filters,
    pageSize,
    lexical,
    total,
    settings,
    rates,
    setPages,
    setMeta,
    onEmpty,
    setLoading,
    setFailed,
    setCols,
  }: {
    filters: Filters;
    pageSize: number;
    lexical: boolean;
    total: number;
    settings: Settings;
    rates: Rates;
    setPages: Dispatch<SetStateAction<Page[]>>;
    setMeta: Dispatch<SetStateAction<{ total: number; count: number }>>;
    onEmpty: () => void;
    setLoading: Dispatch<SetStateAction<Dir | null>>;
    setFailed: Dispatch<SetStateAction<boolean>>;
    setCols: Dispatch<SetStateAction<number>>;
  },
) {
  const { t } = useUi();
  const path = useCallback(
    (n: number) =>
      `/api/search?${searchQuery(filters, n, pageSize)}&fields=card${lexical ? "&sem=0" : ""}`,
    [filters, pageSize, lexical],
  );
  /** the index of each page's first grid child and past the last page's, at the columns last drawn */
  const starts = useCallback(
    (p: Page[]) => pageStarts(p, pageSize, r.now.current.cols),
    [r, pageSize],
  );

  /**
   * The first tile in view and its top in the viewport; a box or a silhouette in view above it may stand in for
   * it, as what a change replaces. With none in view, what stays above.
   */
  const anchorNow = useCallback(() => {
    const g = r.grid.current;
    if (!g) return null;
    const at = starts(r.now.current.pages);
    const drawn = at[at.length - 1];
    const i = anchorAt(
      firstInView(g.children, at[0], drawn, covered()),
      drawn,
      innerHeight,
      (j) => g.children[j].getBoundingClientRect().top,
      (j) => !!(g.children[j] as HTMLElement).dataset.item,
    );
    const el = g.children[i];
    return { el, top: el.getBoundingClientRect().top };
  }, [r, starts]);

  /** Runs a change of what is drawn, keeping the anchor (anchorNow) where it is (use-result-place.ts). */
  const keep = useCallback(
    (change: () => void, sync = false) => {
      const a = anchorNow();
      if (a) r.anchor.current = { el: a.el, at: a.top + scrollY };
      if (sync) change();
      else startTransition(change);
    },
    [r, anchorNow],
  );

  /** Puts a change in now, or once scrolling stops when it is above the reader; one per `key`. */
  const above = useCallback(
    (key: string, change: () => void, isAbove: boolean) => {
      if (isAbove && r.scrolling.current) r.held.current.set(key, change);
      else change();
    },
    [r],
  );

  // template :1213-1225, the in-flight guard and the loading state, with the page read for real. A page read
  // into its box (`inPlace`) shows its own failure there; the next page's shows at the end.
  const load = useCallback(
    (
      n: number,
      place: (p: Page[], fresh: Tile[]) => Page[],
      dir: Dir,
      inPlace = false,
    ) => {
      if (r.busy.current) return;
      r.busy.current = true;
      setLoading(dir);
      const done = (change: () => void) =>
        above(
          `page ${n}`,
          () => {
            keep(() => {
              setLoading(null);
              change();
            });
          },
          dir === "prev",
        );
      api<SearchResponse>(path(n))
        .then(async (res) => {
          const toTiles = (xs: SearchResponse["items"]) =>
            xs.map((i) => tileOf(i, settings, rates, t));
          if (
            res.count === 0 ||
            (r.ver.current !== undefined &&
              res.recommendationVersion !== r.ver.current)
          ) {
            const { fetchRebased, withRebased } = await import("./page-pool");
            const next = await fetchRebased(r.now.current.pages, n, res, (p) =>
              api<SearchResponse>(path(p)),
            );
            if (next.count === 0) {
              done(() => {
                r.now.current.pages = [];
                onEmpty();
              });
              return;
            }
            const tiles = new Map(
              [...next.pages].map(([p, xs]) => [p, toTiles(xs)]),
            );
            done(() => {
              r.ver.current = next.version;
              setMeta({ total: next.totalPages, count: next.count });
              setPages((p) => withRebased(p, tiles, next.totalPages));
            });
            return;
          }
          const fresh = toTiles(res.items);
          done(() => {
            r.ver.current = res.recommendationVersion;
            setPages((p) => place(p, fresh));
          });
        })
        .catch(() => {
          r.restoring.current = null;
          done(() =>
            inPlace ? setPages((p) => withFailed(p, n, true)) : setFailed(true),
          );
        });
    },
    [
      r,
      path,
      keep,
      above,
      settings,
      rates,
      t,
      setPages,
      setMeta,
      onEmpty,
      setLoading,
      setFailed,
    ],
  );

  const loadNext = useCallback(() => {
    const last = r.now.current.pages.at(-1);
    if (!last) return;
    if (last.partial) {
      const seen = new Set(last.tiles.map((i) => i.id));
      const { rest } = last;
      if (rest) keep(() => setPages((p) => withRest(p, last.n, rest, seen)));
      else load(last.n, (p, fresh) => withRest(p, last.n, fresh, seen), "next");
    } else if (last.n < total)
      load(last.n + 1, (p, fresh) => withNext(p, last.n, fresh), "next");
  }, [r, load, keep, setPages, total]);

  /** Reads page `n` into its box. */
  const loadInto = useCallback(
    (n: number, dir: Dir) =>
      load(n, (p, fresh) => withInto(p, n, fresh, dir), dir, true),
    [load],
  );

  /**
   * The grid's columns, and from a tile drawn its height and the row pitch, which size the boxes standing for pages
   * not read and tiles not drawn yet; returns the tile's height. Read before the grid is drawn for new columns, the
   * height is the old layout's, so the results measure again once it is (result-pages.tsx).
   */
  const measure = () => {
    const g = r.grid.current;
    if (!g) return 0;
    const style = getComputedStyle(g);
    // a page's box drawn for more columns spans past the last one and adds implicit columns, tiles flowing into
    // them: held at 0px, they are left out (lib/grid.ts columnCount); drawn for the right columns, there are none
    g.style.gridAutoColumns = "0px";
    setCols(columnCount(style.gridTemplateColumns));
    const tile = g.querySelector<HTMLElement>("[data-item]");
    if (!tile) return 0;
    // the column lib/deep-start.ts gave the server's first tile goes: the pages put above it in the same commit
    // (use-result-place.ts) hold it there, and a later change of columns moves it with them
    tile.style.gridColumn = "";
    // a row is a tile's height, a box for one row too (PageTiles, a page's lead and tail); a page's whole rows add
    // a pitch, the height and the gap, for each row after the first (result-pages.tsx PageBoxes). The height is
    // its content's: a tile sharing a row with a box is stretched to the box, which would keep a wrong height
    const h =
      (tile.lastElementChild as Element).getBoundingClientRect().bottom -
      tile.getBoundingClientRect().top;
    g.style.setProperty("--_tile-h", `${h}px`);
    g.style.setProperty(
      "--_pitch",
      `${h + (Number.parseFloat(style.rowGap) || 0)}px`,
    );
    return h;
  };

  return {
    starts,
    anchorNow,
    keep,
    above,
    load,
    loadNext,
    loadInto,
    measure,
  };
}

export type PageReads = ReturnType<typeof usePageReads>;
