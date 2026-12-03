import { afterEach, expect, jest, test } from "bun:test";
import {
  anchorAt,
  createScrollSettler,
  firstBelow,
  framePages,
  pageToRead,
  restoreStep,
} from "./result-frame";
import type { Page } from "./result-pages";

type T = { id: number };
const tile = (id: number): T => ({ id });

test("firstBelow finds the first child reaching below the edge, the last when none does", () => {
  const bottoms = [100, 200, 300, 400];
  const at = (i: number) => bottoms[i];
  expect(firstBelow(0, 4, 250, at)).toBe(2);
  expect(firstBelow(0, 4, 200, at)).toBe(2);
  expect(firstBelow(0, 4, 50, at)).toBe(0);
  expect(firstBelow(0, 4, 999, at)).toBe(3);
  expect(firstBelow(1, 3, 50, at)).toBe(1);
});

test("anchorAt takes the first tile within the viewport, else the child it started from", () => {
  const tops = [-50, 100, 200, 1000];
  const top = (i: number) => tops[i];
  expect(anchorAt(0, 4, 900, top, (i) => i >= 2)).toBe(2);
  expect(anchorAt(0, 4, 900, top, (i) => i === 3)).toBe(0);
  expect(anchorAt(1, 4, 900, top, () => true)).toBe(1);
});

test("framePages keeps pages whose state matches distance", () => {
  const p: Page<T>[] = [
    { n: 1, tiles: [tile(1)], collapsed: true },
    { n: 2, tiles: [tile(2)] },
    { n: 3, tiles: [tile(3)], collapsed: true },
  ];
  const next = framePages(
    p,
    [-5000, 0, 3000],
    [-1900, 3000, 6000],
    900,
    () => true,
  );
  expect(next.every((q, j) => q === p[j])).toBe(true);
});

test("framePages collapses far pages unless blocked, and expands near ones", () => {
  const p: Page<T>[] = [
    { n: 1, tiles: [tile(1), tile(2)] },
    { n: 2, tiles: [tile(3)], collapsed: true },
    { n: 3, tiles: [tile(4)] },
  ];
  const tops = [-5000, -500, 3500];
  const bottoms = [-1900, 800, 6000];

  const guarded = framePages(p, tops, bottoms, 900, (j) => j !== 0);
  expect(guarded[0]).toBe(p[0]);
  expect(guarded[1]).toEqual({ n: 2, tiles: [tile(3)] });
  expect(guarded[2]).toEqual({ n: 3, tiles: [tile(4)], collapsed: true });
});

test("framePages leaves unread pages as they are, near or far", () => {
  const p: Page<T>[] = [
    { n: 1, tiles: [], unread: true },
    { n: 2, tiles: [], unread: true },
  ];
  const next = framePages(p, [-9000, 0], [-5000, 800], 900, () => true);
  expect(next[0]).toBe(p[0]);
  expect(next[1]).toBe(p[1]);
});

test("pageToRead takes the unread page nearest the page in view, skipping far and failed ones", () => {
  const p: Page<T>[] = [
    { n: 1, tiles: [], unread: true },
    { n: 2, tiles: [], unread: true },
    { n: 3, tiles: [], unread: true },
    { n: 4, tiles: [tile(1)] },
  ];
  const tops = [-9000, -2500, -1200, 0];
  const bottoms = [-5000, -1200, 0, 900];
  expect(pageToRead(p, [], tops, bottoms, 900, 3)).toBe(3);
  expect(pageToRead(p, [3], tops, bottoms, 900, 3)).toBe(2);
  const read = p.with(1, { n: 2, tiles: [tile(2)] });
  expect(pageToRead(read, [3], tops, bottoms, 900, 3)).toBeUndefined();
});

test("restoreStep ends at the place, reads on while short of it, and stops when nothing is left", () => {
  expect(restoreStep(0.5, 3, 9)).toBe("done");
  expect(restoreStep(-40, 3, 9)).toBe("done");
  expect(restoreStep(1.5, 3, 9)).toBe("read");
  expect(restoreStep(40, 3, 9)).toBe("read");
  expect(restoreStep(40, 9, 9)).toBe("done");
  expect(restoreStep(undefined, 3, 9)).toBe("done");
});

afterEach(() => {
  jest.useRealTimers();
});

test("createScrollSettler waits for scrollend when supported and cleans up on dispose", () => {
  const listeners = new Map<string, EventListener>();
  let settled = 0;
  const target = {
    onscrollend: null,
    addEventListener: (
      type: string,
      fn: EventListenerOrEventListenerObject,
    ) => {
      listeners.set(type, fn as EventListener);
    },
    removeEventListener: (type: string) => {
      listeners.delete(type);
    },
  };
  const settler = createScrollSettler(() => settled++, 200, target);
  expect(listeners.has("scrollend")).toBe(true);

  listeners.get("scrollend")?.(new Event("scrollend"));
  expect(settled).toBe(0);

  settler.mark();
  listeners.get("scrollend")?.(new Event("scrollend"));
  expect(settled).toBe(1);

  settler.dispose();
  expect(listeners.has("scrollend")).toBe(false);
});

test("createScrollSettler debounces with fallback timer when scrollend is absent", () => {
  jest.useFakeTimers();
  let settled = 0;
  const target = {
    addEventListener: () => {},
    removeEventListener: () => {},
  };
  const settler = createScrollSettler(() => settled++, 200, target);
  settler.mark();
  jest.advanceTimersByTime(150);
  settler.mark();
  jest.advanceTimersByTime(150);
  expect(settled).toBe(0);
  jest.advanceTimersByTime(50);
  expect(settled).toBe(1);

  settler.mark();
  settler.dispose();
  jest.advanceTimersByTime(300);
  expect(settled).toBe(1);
});
