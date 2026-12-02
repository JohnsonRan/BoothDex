"use client";
// Paged search loader with explicit reducer state, AbortController cancellation and ID deduplication.

import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useReducer,
  useRef,
} from "react";
import { useUi } from "@/components/providers";
import { api } from "@/lib/api";
import type { SearchResponse } from "@/lib/api-types";
import { type Filters, searchQuery } from "@/lib/catalog";
import type { Rates, Settings } from "@/lib/settings-core";
import { type Tile, tileOf } from "./item-tile";
import { type LoaderAction, reducer } from "./loader-state";

export type { LoaderAction, LoaderState, Page } from "./loader-state";

export type KeepFn = (change: () => void) => void;

export function usePageLoader({
  page,
  total,
  count,
  pageSize,
  tiles,
  filters,
  lexical,
  recVer,
  settings,
  rates,
  onEmpty,
}: {
  page: number;
  total: number;
  count: number;
  pageSize: number;
  tiles: Tile[];
  filters: Filters;
  lexical: boolean;
  recVer?: number;
  settings: Settings;
  rates: Rates;
  onEmpty: () => void;
}) {
  const { t } = useUi();
  const [state, dispatch] = useReducer(reducer, {
    pages: [{ n: page, tiles }],
    firstRequestedPage: page,
    lastRequestedPage: page,
    meta: { total, count },
    status: "idle",
  });
  const stateRef = useRef(state);
  const verRef = useRef(recVer);
  const abortRef = useRef<AbortController | null>(null);
  const prevAbortRef = useRef<AbortController | null>(null);
  useLayoutEffect(() => {
    stateRef.current = state;
  });
  useEffect(
    () => () => {
      abortRef.current?.abort();
      abortRef.current = null;
      prevAbortRef.current?.abort();
      prevAbortRef.current = null;
    },
    [],
  );

  const path = useCallback(
    (n: number) =>
      `/api/search?${searchQuery(filters, n, pageSize)}&fields=card&facets=0${lexical ? "&sem=0" : ""}`,
    [filters, pageSize, lexical],
  );

  /**
   * Reads page `n` and, once `ready` settles, commits it through `keep` as `step`'s action, or as a rebase of every
   * loaded page when the recommendation pool changed. Resolves true once committed, false when aborted or the
   * results emptied; rejects when a read fails.
   */
  const read = useCallback(
    async (
      n: number,
      controller: AbortController,
      keep: KeepFn,
      step: (fresh: Tile[], res: SearchResponse) => LoaderAction,
      ready?: Promise<unknown>,
    ) => {
      const { signal } = controller;
      const toTiles = (xs: SearchResponse["items"]) =>
        xs.map((i) => tileOf(i, settings, rates, t));
      const res = await api<SearchResponse>(path(n), { signal });
      if (signal.aborted) return false;
      if (
        res.count === 0 ||
        (verRef.current !== undefined &&
          res.recommendationVersion !== verRef.current)
      ) {
        const { fetchRebased } = await import("./page-pool");
        const next = await fetchRebased(stateRef.current.pages, n, res, (p) =>
          api<SearchResponse>(path(p), { signal }),
        );
        if (signal.aborted) return false;
        if (next.count === 0) {
          onEmpty();
          return false;
        }
        const mapped = new Map(
          [...next.pages].map(([p, xs]) => [p, toTiles(xs)]),
        );
        if (ready) await ready;
        if (signal.aborted) return false;
        // the rebase replaces every loaded page: a read the other way would land on the old pool
        for (const other of [abortRef, prevAbortRef])
          if (other.current && other.current !== controller) {
            other.current.abort();
            other.current = null;
          }
        verRef.current = next.version;
        keep(() =>
          dispatch({
            type: "rebase",
            tiles: mapped,
            totalPages: next.totalPages,
            count: next.count,
            requested: n,
          }),
        );
        return true;
      }
      const fresh = toTiles(res.items);
      if (ready) await ready;
      if (signal.aborted) return false;
      verRef.current = res.recommendationVersion;
      keep(() => dispatch(step(fresh, res)));
      return true;
    },
    [path, settings, rates, t, onEmpty],
  );

  const loadNext = useCallback(
    (keep: KeepFn) => {
      const cur = stateRef.current;
      if (
        abortRef.current ||
        cur.status !== "idle" ||
        cur.lastRequestedPage >= cur.meta.total
      )
        return;
      const nextPage = cur.lastRequestedPage + 1;
      const controller = new AbortController();
      abortRef.current = controller;
      dispatch({ type: "start" });
      read(nextPage, controller, keep, (fresh, res) => ({
        type: "append",
        nextPage,
        fresh,
        totalPages: res.totalPages,
        count: res.count,
      }))
        .catch((err) => {
          if (
            controller.signal.aborted ||
            (err instanceof DOMException && err.name === "AbortError")
          )
            return;
          dispatch({ type: "error" });
        })
        .finally(() => {
          if (abortRef.current === controller) abortRef.current = null;
        });
    },
    [read],
  );

  /**
   * Reads the page before the earliest one and commits it above once `ready` settles (the pull's spring has
   * come to rest). Resolves "landed" once committed, "failed" when the read failed, and "dropped" when nothing
   * was read: another read is in flight, it was aborted (a rebase the other way, an unmount), or the results emptied.
   */
  const loadPrev = useCallback(
    async (
      keep: KeepFn,
      ready: Promise<unknown>,
    ): Promise<"landed" | "failed" | "dropped"> => {
      const prevPage = stateRef.current.firstRequestedPage - 1;
      if (prevAbortRef.current || prevPage < 1) return "dropped";
      const controller = new AbortController();
      prevAbortRef.current = controller;
      try {
        const landed = await read(
          prevPage,
          controller,
          keep,
          (fresh, res) => ({
            type: "prepend",
            prevPage,
            fresh,
            totalPages: res.totalPages,
            count: res.count,
          }),
          ready,
        );
        return landed ? "landed" : "dropped";
      } catch {
        return controller.signal.aborted ? "dropped" : "failed";
      } finally {
        if (prevAbortRef.current === controller) prevAbortRef.current = null;
      }
    },
    [read],
  );

  return { state, stateRef, verRef, dispatch, loadNext, loadPrev };
}

export type PageLoader = ReturnType<typeof usePageLoader>;
