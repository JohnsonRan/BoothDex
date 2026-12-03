"use client";
// Viewport scroll tracking, ResizeObserver relayout anchoring, reads of the unread pages near view, and history URL
// snapshot persistence.

import { type Dispatch, type RefObject, useEffect } from "react";
import { flushSync } from "react-dom";
import { covered } from "@/components/catalog/band/band-edge";
import {
  createScrollSettler,
  firstBelow,
  framePages,
  pageToRead,
} from "@/lib/result-frame";
import {
  pageAt,
  pageStarts,
  resultsQuery,
  SNAPSHOT,
  type Snapshot,
  withPage,
} from "@/lib/result-pages";
import { showInView } from "./page-in-view";
import type { KeepFn, LoaderAction, LoaderState } from "./use-page-loader";
import type { Anchor } from "./use-result-scroll";

const SETTLE_MS = 200;

export function useScrollViewport({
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
  loadAbove,
  measure,
  anchorNow,
  keep,
  setMask,
}: {
  page: number;
  pageSize: number;
  key: string;
  lexical: boolean;
  grid: RefObject<HTMLDivElement | null>;
  anchor: RefObject<Anchor | null>;
  seen: RefObject<{ el: Element; top: number } | null>;
  restoring: RefObject<Snapshot | null>;
  place: RefObject<Snapshot | null>;
  width: RefObject<number>;
  colsRef: RefObject<number>;
  tick: RefObject<() => void>;
  stateRef: RefObject<LoaderState>;
  dispatch: Dispatch<LoaderAction>;
  loadAbove: (n: number, keep: KeepFn) => void;
  measure: () => number;
  anchorNow: () => { el: Element; top: number } | null;
  keep: KeepFn;
  setMask: (mask: undefined) => void;
}) {
  // biome-ignore lint/correctness/useExhaustiveDependencies: reads latest state through refs
  useEffect(() => {
    let frame = 0;
    let shown = page;
    let saved = true;
    let sizedY = Number.NaN;
    let rewatch = 0;
    const own = resultsQuery(location.search);

    const save = () => {
      const g = grid.current;
      const p = stateRef.current.pages;
      const i = p.findIndex((q) => q.n === shown);
      if (!g || i < 0 || restoring.current) return false;
      if (resultsQuery(location.search) !== own) return true;
      const { starts } = pageStarts(p, colsRef.current, pageSize);
      if (starts[i + 1] <= starts[i]) return false;
      const edge = covered();
      const el = g.children[
        firstBelow(
          starts[i],
          starts[i + 1],
          edge,
          (j) => g.children[j].getBoundingClientRect().bottom,
        )
      ] as HTMLElement | undefined;
      const id = Number(el?.dataset.item);
      if (!el || !id) return false;
      const snap: Snapshot = {
        key,
        page: shown,
        id,
        top: el.getBoundingClientRect().top - edge,
      };
      place.current = snap;
      history.replaceState(
        { ...history.state, [SNAPSHOT]: snap },
        "",
        `${location.pathname}${withPage(location.search, shown, lexical)}`,
      );
      return true;
    };

    const run = () => {
      frame = 0;
      const g = grid.current;
      const { pages: p } = stateRef.current;
      if (!g || !p.length) return;
      if (
        g.clientWidth === width.current &&
        (scrollY !== sizedY || !seen.current?.el.isConnected)
      ) {
        seen.current = anchorNow();
        sizedY = Number.NaN;
      }
      const kids = g.children;
      const { starts } = pageStarts(p, colsRef.current, pageSize);
      if (starts[starts.length - 1] <= 0) return;
      const h = innerHeight;
      const tops = p.map(
        (_, j) => kids[starts[j]]?.getBoundingClientRect().top ?? 0,
      );
      const bottoms = p.map((_, j) => {
        const lastIdx = starts[j + 1] - 1;
        return lastIdx >= starts[j]
          ? (kids[lastIdx]?.getBoundingClientRect().bottom ?? tops[j])
          : tops[j];
      });
      const c = covered();
      const i = pageAt(tops, (c + h) / 2);
      if (!restoring.current && (p[i].n !== shown || !saved)) {
        if (p[i].n !== shown) {
          shown = p[i].n;
          showInView(shown);
        }
        saved = save();
      }
      const focused = document.activeElement;
      const next = framePages(p, tops, bottoms, h, (j) => {
        if (!focused) return true;
        for (let idx = starts[j]; idx < starts[j + 1]; idx++) {
          if (kids[idx]?.contains(focused)) return false;
        }
        return true;
      });
      if (next.some((q, j) => q !== p[j])) {
        keep(() => dispatch({ type: "collapse", expected: p, pages: next }));
      }
      const unread = pageToRead(
        p,
        stateRef.current.failed,
        tops,
        bottoms,
        h,
        i,
      );
      if (unread !== undefined) loadAbove(unread, keep);
    };

    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(run);
    };
    const settler = createScrollSettler(() => {
      saved = save();
      schedule();
    }, SETTLE_MS);
    const onScroll = () => {
      schedule();
      settler.mark();
    };
    const sized = new ResizeObserver(() => {
      const g = grid.current;
      if (!g || g.clientWidth === width.current) return;
      width.current = g.clientWidth;
      sized.disconnect();
      rewatch = requestAnimationFrame(watch);
      const a = seen.current;
      const pending = anchor.current;
      anchor.current = null;
      flushSync(() => {
        setMask(undefined);
        measure();
      });
      if (restoring.current) return;
      if (a?.el.isConnected)
        scrollBy(0, a.el.getBoundingClientRect().top - a.top);
      sizedY = scrollY;
      const now = pending && anchorNow();
      if (now)
        anchor.current = {
          el: now.el,
          at: now.top + scrollY,
          pages: pending.pages,
        };
    });
    const watch = () => sized.observe(grid.current as HTMLDivElement);
    tick.current = schedule;
    schedule();
    addEventListener("scroll", onScroll, { passive: true });
    watch();
    return () => {
      cancelAnimationFrame(frame);
      cancelAnimationFrame(rewatch);
      settler.dispose();
      showInView(undefined);
      tick.current = () => {};
      removeEventListener("scroll", onScroll);
      sized.disconnect();
    };
  }, []);
}
