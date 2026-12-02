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
import {
  type Page as ResultPage,
  withNext,
  withRebased,
} from "@/lib/result-pages";
import type { Rates, Settings } from "@/lib/settings-core";
import { type Tile, tileOf } from "./item-tile";

export type Page = ResultPage<Tile>;

export type LoaderState = {
  pages: Page[];
  lastRequestedPage: number;
  meta: { total: number; count: number };
  status: "idle" | "loading" | "error";
};

export type LoaderAction =
  | { type: "start" }
  | {
      type: "append";
      nextPage: number;
      fresh: Tile[];
      totalPages: number;
      count: number;
    }
  | {
      type: "rebase";
      tiles: Map<number, Tile[]>;
      totalPages: number;
      count: number;
      nextPage: number;
    }
  | {
      type: "restore";
      pages: Page[];
      meta: { total: number; count: number };
      lastRequestedPage: number;
    }
  | { type: "collapse"; expected: Page[]; pages: Page[] }
  | { type: "error" }
  | { type: "retry" };

function reducer(state: LoaderState, action: LoaderAction): LoaderState {
  switch (action.type) {
    case "start":
      return { ...state, status: "loading" };
    case "append":
      if (state.lastRequestedPage >= action.nextPage) return state;
      return {
        pages: withNext(state.pages, action.nextPage, action.fresh),
        lastRequestedPage: action.nextPage,
        meta: { total: action.totalPages, count: action.count },
        status: "idle",
      };
    case "rebase":
      return {
        pages: withRebased(state.pages, action.tiles, action.totalPages),
        lastRequestedPage: Math.min(
          action.nextPage,
          Math.max(1, action.totalPages),
        ),
        meta: { total: action.totalPages, count: action.count },
        status: "idle",
      };
    case "restore":
      return {
        pages: action.pages,
        lastRequestedPage: action.lastRequestedPage,
        meta: action.meta,
        status: "idle",
      };
    case "collapse":
      return state.pages === action.expected
        ? { ...state, pages: action.pages }
        : state;
    case "error":
      return { ...state, status: "error" };
    case "retry":
      return { ...state, status: "idle" };
  }
}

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
    lastRequestedPage: page,
    meta: { total, count },
    status: "idle",
  });
  const stateRef = useRef(state);
  const verRef = useRef(recVer);
  const abortRef = useRef<AbortController | null>(null);
  useLayoutEffect(() => {
    stateRef.current = state;
  });
  useEffect(
    () => () => {
      abortRef.current?.abort();
      abortRef.current = null;
    },
    [],
  );

  const path = useCallback(
    (n: number) =>
      `/api/search?${searchQuery(filters, n, pageSize)}&fields=card&facets=0${lexical ? "&sem=0" : ""}`,
    [filters, pageSize, lexical],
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

      const toTiles = (xs: SearchResponse["items"]) =>
        xs.map((i) => tileOf(i, settings, rates, t));

      api<SearchResponse>(path(nextPage), { signal: controller.signal })
        .then(async (res) => {
          if (controller.signal.aborted) return;
          if (
            res.count === 0 ||
            (verRef.current !== undefined &&
              res.recommendationVersion !== verRef.current)
          ) {
            const { fetchRebased } = await import("./page-pool");
            const next = await fetchRebased(
              stateRef.current.pages,
              nextPage,
              res,
              (p) =>
                api<SearchResponse>(path(p), { signal: controller.signal }),
            );
            if (controller.signal.aborted) return;
            if (next.count === 0) {
              onEmpty();
              return;
            }
            const mapped = new Map(
              [...next.pages].map(([p, xs]) => [p, toTiles(xs)]),
            );
            verRef.current = next.version;
            keep(() =>
              dispatch({
                type: "rebase",
                tiles: mapped,
                totalPages: next.totalPages,
                count: next.count,
                nextPage,
              }),
            );
            return;
          }
          const fresh = toTiles(res.items);
          verRef.current = res.recommendationVersion;
          keep(() =>
            dispatch({
              type: "append",
              nextPage,
              fresh,
              totalPages: res.totalPages,
              count: res.count,
            }),
          );
        })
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
    [path, settings, rates, t, onEmpty],
  );

  return { state, stateRef, verRef, dispatch, loadNext };
}

export type PageLoader = ReturnType<typeof usePageLoader>;
