"use client";
// Scroll tracking, block-collapse virtualization, anchor preservation, the pages above a start past page 1, and
// Back/reload scroll restoration.

import {
  type Dispatch,
  type SetStateAction,
  startTransition,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { covered } from "@/components/catalog/band/band-edge";
import { columnCount } from "@/lib/grid";
import { anchorAt, firstBelow, restoreStep } from "@/lib/result-frame";
import {
  drawnWith,
  type Kept,
  pageStarts,
  readSnapshot,
  restorePlan,
  SCREENS,
  type Snapshot,
} from "@/lib/result-pages";
import type { Settings } from "@/lib/settings-core";
import type { KeepFn, Page, PageLoader } from "./use-page-loader";
import { useScrollViewport } from "./use-scroll-viewport";

/**
 * A tile to keep in place through a change of the pages: its document top before the change, and the pages it was
 * taken with. It is spent on the commit that changes them; another commit (a read starting, a retry) may land first.
 */
export type Anchor = { el: Element; at: number; pages: Page[] };

const MARGIN = `${SCREENS * 100}%`;

/** Recent pages kept in memory for Back/Forward navigation to the same search results. */
let kept:
  | (Kept<Page> & {
      drawn: string;
      place: Snapshot | null;
      meta: { total: number; count: number };
      lastRequestedPage: number;
      ver?: number;
    })
  | undefined;

export function useResultScroll(
  loader: PageLoader,
  {
    page,
    cols,
    key,
    lexical,
    hasNext,
    end,
    settings,
    setCols,
    setMask,
  }: {
    page: number;
    cols: number;
    key: string;
    lexical: boolean;
    hasNext: boolean;
    end: string | undefined;
    settings: Settings;
    setCols: Dispatch<SetStateAction<number>>;
    setMask: (mask: undefined) => void;
  },
) {
  const { state, stateRef, verRef, dispatch, loadNext, pageSize } = loader;
  const grid = useRef<HTMLDivElement>(null);
  const endSentinel = useRef<HTMLDivElement>(null);
  const anchor = useRef<Anchor | null>(null);
  const seen = useRef<{ el: Element; top: number } | null>(null);
  const restoring = useRef<Snapshot | null>(null);
  const place = useRef<Snapshot | null>(null);
  const width = useRef(0);
  const colsRef = useRef(1);
  /** a measure found no tile to read the row from (only blocks drawn): the next commit with one measures again */
  const unmeasured = useRef(false);
  const tick = useRef(() => {});
  const [refs] = useState(() => ({ grid, end: endSentinel }));

  const measure = useCallback(() => {
    const g = grid.current;
    if (!g) return 0;
    const style = getComputedStyle(g);
    g.style.gridAutoColumns = "0px";
    const nextCols = columnCount(style.gridTemplateColumns);
    colsRef.current = nextCols;
    setCols(nextCols);
    const tile = g.querySelector<HTMLElement>("[data-item]");
    unmeasured.current = !tile;
    if (!tile) return 0;
    const h =
      (tile.lastElementChild as Element).getBoundingClientRect().bottom -
      tile.getBoundingClientRect().top;
    g.style.setProperty("--_tile-h", `${h}px`);
    g.style.setProperty(
      "--_pitch",
      `${h + (Number.parseFloat(style.rowGap) || 0)}px`,
    );
    return h;
  }, [setCols]);

  const anchorNow = useCallback(() => {
    const g = grid.current;
    if (!g) return null;
    const { starts } = pageStarts(
      stateRef.current.pages,
      colsRef.current,
      pageSize,
    );
    const drawn = starts[starts.length - 1];
    if (drawn <= 0) return null;
    const i = anchorAt(
      firstBelow(
        starts[0],
        drawn,
        covered(),
        (j) => g.children[j].getBoundingClientRect().bottom,
      ),
      drawn,
      innerHeight,
      (j) => g.children[j].getBoundingClientRect().top,
      (j) => !!(g.children[j] as HTMLElement).dataset.item,
    );
    const el = g.children[i];
    return el ? { el, top: el.getBoundingClientRect().top } : null;
  }, [stateRef, pageSize]);

  const hold = useCallback(() => {
    const a = anchorNow();
    if (a)
      anchor.current = {
        el: a.el,
        at: a.top + scrollY,
        pages: stateRef.current.pages,
      };
  }, [anchorNow, stateRef]);

  const keep: KeepFn = useCallback(
    (change) => {
      hold();
      startTransition(change);
    },
    [hold],
  );

  const position = useCallback(() => {
    const s = restoring.current;
    if (!s) return;
    const el = grid.current?.querySelector(`[data-item="${s.id}"]`);
    const edge = covered();
    if (el)
      scrollTo(0, el.getBoundingClientRect().top + scrollY - edge - s.top);
    const cur = stateRef.current;
    const offset = el
      ? el.getBoundingClientRect().top - edge - s.top
      : undefined;
    if (restoreStep(offset, cur.lastRequestedPage, cur.meta.total) === "read") {
      loadNext(keep);
    } else {
      restoring.current = null;
    }
  }, [stateRef, loadNext, keep]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: a retry (`failed`) changes no pages but must be read
  useLayoutEffect(() => {
    if (state.status === "error") restoring.current = null;
    // the blocks a resize left at the old row's height take the new one, kept in place with the rest below
    if (unmeasured.current) measure();
    const a = anchor.current;
    const landed = !!a && a.pages !== state.pages;
    if (landed) anchor.current = null;
    if (restoring.current) position();
    else if (landed && a.el.isConnected) {
      const moved = a.el.getBoundingClientRect().top + scrollY - a.at;
      if (Math.abs(moved) >= 1) scrollBy(0, moved);
    }
    tick.current();
  }, [state.pages, state.status, state.failed, position, measure]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: re-measure whenever column count updates
  useLayoutEffect(() => {
    measure();
  }, [cols, measure]);

  // A reload, Back or Forward to these results: the entry says where the reader was. A start past page 1 puts the
  // pages before it above it unread, each a full page's blocks, so every tile stands where it stood when the reader
  // scrolled down to it and the place can be restored with the rows above it; they are read as they come near view
  // (use-scroll-viewport.ts). Leaving keeps the pages for a return.
  // biome-ignore lint/correctness/useExhaustiveDependencies: mount/unmount restore and cache snapshot
  useLayoutEffect(() => {
    history.scrollRestoration = "manual";
    width.current = grid.current?.clientWidth ?? 0;
    const drawn = drawnWith(settings);
    const snap =
      readSnapshot(history.state, key) ??
      (kept?.key === key && kept.drawn !== drawn ? kept.place : null);
    place.current = snap;
    const plan =
      snap &&
      restorePlan(
        snap,
        kept?.drawn === drawn && kept?.ver === verRef.current
          ? kept
          : undefined,
        width.current,
        Date.now(),
      );
    if (plan && "pages" in plan && kept) {
      restoring.current = snap;
      dispatch({
        type: "restore",
        pages: plan.pages,
        meta: kept.meta,
        lastRequestedPage: kept.lastRequestedPage,
      });
    } else {
      if (snap?.page === page) restoring.current = snap;
      // the pages above go in before the first paint, in this commit, with the server's page kept where it was
      // painted (lib/deep-start.ts) or under the restored place
      if (page > 1) {
        // the server's first tile, which stays: the columns measured above do not hold in the DOM until this commit
        const first = grid.current?.querySelector("[data-item]");
        if (first && !restoring.current)
          anchor.current = {
            el: first,
            at: first.getBoundingClientRect().top + scrollY,
            pages: stateRef.current.pages,
          };
        // the column lib/deep-start.ts gave the server's first tile goes once the anchor is taken in the layout it
        // made: the empty cells put before it in this commit (result-pages.tsx, pageStarts lead) hold it there, and
        // a later change of columns moves it with them
        grid.current
          ?.querySelector<HTMLElement>("[data-item]")
          ?.style.removeProperty("grid-column");
        dispatch({ type: "above" });
      } else if (restoring.current) position();
    }
    return () => {
      const cur = stateRef.current;
      kept = cur.pages.some((q) => q.tiles.length > 0)
        ? {
            key,
            drawn,
            place: place.current,
            pages: cur.pages,
            meta: cur.meta,
            lastRequestedPage: cur.lastRequestedPage,
            width: width.current,
            at: Date.now(),
            ver: verRef.current,
          }
        : undefined;
      history.scrollRestoration = "auto";
    };
  }, []);

  useEffect(() => {
    const el = endSentinel.current;
    if (!el || !end || !hasNext || state.status !== "idle") return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) loadNext(keep);
      },
      { rootMargin: `0px 0px ${MARGIN} 0px` },
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [end, hasNext, state.status, loadNext, keep]);

  // Stop Skeleton pulse animationiteration events from bubbling into React during scrolling.
  useEffect(() => {
    const stop = (e: Event) => e.stopPropagation();
    addEventListener("animationiteration", stop, true);
    return () => removeEventListener("animationiteration", stop, true);
  }, []);

  useScrollViewport({
    page,
    pageSize,
    key,
    lexical,
    grid,
    anchor,
    seen,
    restoring,
    place,
    width,
    colsRef,
    tick,
    stateRef,
    dispatch,
    loadAbove: loader.loadAbove,
    measure,
    anchorNow,
    keep,
    setMask,
  });

  return { refs, keep };
}
