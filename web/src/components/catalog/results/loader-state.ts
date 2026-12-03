// The loader's state and its transitions (use-page-loader.ts): the pages read and unread, the range requested, and
// the forward read's status.

import {
  type Page as ResultPage,
  withAbove,
  withFilled,
  withNext,
  withRebased,
} from "@/lib/result-pages";
import type { Tile } from "./item-tile";

export type Page = ResultPage<Tile>;

export type LoaderState = {
  pages: Page[];
  lastRequestedPage: number;
  meta: { total: number; count: number };
  /**
   * the unread pages whose read failed, their notices offering a retry; kept apart from `pages`, so marking one
   * never spends the anchor a read in flight took with them (use-result-scroll.ts Anchor)
   */
  failed: number[];
  /** the forward read at the end sentinel */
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
  /** a start past page 1: the pages before it go above it unread (lib/result-pages.ts withAbove) */
  | { type: "above" }
  | {
      type: "fill";
      n: number;
      fresh: Tile[];
      totalPages: number;
      count: number;
    }
  | { type: "failed"; n: number; failed: boolean }
  | {
      type: "rebase";
      tiles: Map<number, Tile[]>;
      totalPages: number;
      count: number;
      /** the page whose read found the pool changed */
      requested: number;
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

export function reducer(state: LoaderState, action: LoaderAction): LoaderState {
  switch (action.type) {
    case "start":
      return { ...state, status: "loading" };
    case "append":
      if (state.lastRequestedPage >= action.nextPage) return state;
      return {
        ...state,
        pages: withNext(state.pages, action.nextPage, action.fresh),
        lastRequestedPage: action.nextPage,
        meta: { total: action.totalPages, count: action.count },
        status: "idle",
      };
    case "above":
      return { ...state, pages: withAbove(state.pages) };
    case "fill":
      return {
        ...state,
        pages: withFilled(state.pages, action.n, action.fresh),
        meta: { total: action.totalPages, count: action.count },
      };
    case "failed":
      return {
        ...state,
        failed: action.failed
          ? [...state.failed, action.n]
          : state.failed.filter((n) => n !== action.n),
      };
    case "rebase": {
      const pages = withRebased(state.pages, action.tiles, action.totalPages);
      const max = Math.max(1, action.totalPages);
      return {
        pages,
        failed: [],
        // a read above rebased the pages it saw when it started: later pages it lacks are read again forward
        lastRequestedPage: Math.min(
          action.requested > state.lastRequestedPage
            ? action.requested
            : (pages.at(-1)?.n ?? action.requested),
          max,
        ),
        meta: { total: action.totalPages, count: action.count },
        // the read the other way was aborted (use-page-loader.ts read)
        status: "idle",
      };
    }
    case "restore":
      return {
        pages: action.pages,
        failed: [],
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
