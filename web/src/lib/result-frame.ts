// Pure scroll decisions for the results grid (components/catalog/results/use-result-scroll.ts): scroll settling,
// viewport anchor selection, block-collapse virtualization, which unread page to read, and scroll-restore continuation.

import { isFar, type Page } from "./result-pages";

type ScrollTarget = Pick<Window, "addEventListener" | "removeEventListener"> & {
  onscrollend?: unknown;
};

/**
 * Calls `onSettle` once scrolling finishes: immediately on native `scrollend` where supported, otherwise
 * after `fallbackMs` without a scroll event.
 */
export function createScrollSettler(
  onSettle: () => void,
  fallbackMs = 200,
  target: ScrollTarget = window,
) {
  const native = "onscrollend" in target;
  let active = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const finish = () => {
    clearTimeout(timer);
    timer = undefined;
    if (!active) return;
    active = false;
    onSettle();
  };
  if (native) target.addEventListener("scrollend", finish, { passive: true });
  return {
    mark: () => {
      active = true;
      if (!native) {
        clearTimeout(timer);
        timer = setTimeout(finish, fallbackMs);
      }
    },
    dispose: () => {
      clearTimeout(timer);
      timer = undefined;
      active = false;
      if (native) target.removeEventListener("scrollend", finish);
    },
  };
}

/**
 * The index of the first of the children `[from, to)` reaching below `edge`, given each one's bottom (they ascend
 * in grid order); the last of them when none does.
 */
export function firstBelow(
  from: number,
  to: number,
  edge: number,
  bottom: (i: number) => number,
) {
  let lo = from;
  let hi = to - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (bottom(mid) > edge) hi = mid;
    else lo = mid + 1;
  }
  return lo;
}

/**
 * The child to keep in place through a change: the first tile from `from` on that starts within the viewport's
 * `height`, else `from` itself.
 */
export function anchorAt(
  from: number,
  to: number,
  height: number,
  top: (i: number) => number,
  isTile: (i: number) => boolean,
) {
  for (let j = from; j < to; j++) {
    if (top(j) > height) break;
    if (isTile(j)) return j;
  }
  return from;
}

/** Collapses pages more than SCREENS away from the viewport when `canCollapse(j)` allows, and expands near ones. */
export function framePages<T>(
  pages: Page<T>[],
  tops: number[],
  bottoms: number[],
  height: number,
  canCollapse: (j: number) => boolean,
): Page<T>[] {
  return pages.map((q, j) => {
    if (q.unread) return q;
    const far = isFar(tops[j], bottoms[j], height);
    if (far === !!q.collapsed) return q;
    if (far && !canCollapse(j)) return q;
    return far ? { ...q, collapsed: true } : { n: q.n, tiles: q.tiles };
  });
}

/** The unread page to read: of those not `failed` and not far from view, the one nearest page index `at`. */
export function pageToRead<T>(
  pages: Page<T>[],
  failed: number[],
  tops: number[],
  bottoms: number[],
  height: number,
  at: number,
): number | undefined {
  let best: number | undefined;
  pages.forEach((q, j) => {
    if (!q.unread || failed.includes(q.n) || isFar(tops[j], bottoms[j], height))
      return;
    if (best === undefined || Math.abs(j - at) < Math.abs(best - at)) best = j;
  });
  return best === undefined ? undefined : pages[best].n;
}

/**
 * A return's next step once the restored tile was scrolled to: `offset` is how far it still stands from its place
 * (undefined when it is not drawn yet). When `offset >= 1` (the viewport is still clamped above target), the next
 * page is read while one remains ("read"), else "done".
 */
export function restoreStep(
  offset: number | undefined,
  lastPage: number,
  total: number,
): "done" | "read" {
  if (offset !== undefined && offset >= 1 && lastPage < total) return "read";
  return "done";
}
