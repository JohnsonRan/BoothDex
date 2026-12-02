"use client";
// Pull to load the page above results opened past page 1 (result-pages.tsx loads this only then). At the top,
// scrolling further up (wheel or touch) stretches the results down against a resistance; let go past the arm
// distance, they spring to a hold while the page above loads, and as it lands the hold turns into scroll, so
// nothing moves. ArrowUp, PageUp and Home at the top load it the same way. Reduced motion loads without the stretch.

import { type RefObject, useEffect, useLayoutEffect, useRef } from "react";
import { EASE, PULL, prefersReducedMotion } from "@/lib/motion";
import type { KeepFn, PageLoader } from "./use-page-loader";

export type PullPhase = "idle" | "armed" | "loading" | "failed";

/** What result-pages.tsx calls after each commit that moved the earliest page read (after the grid kept its anchor). */
export type PullControl = { settle: () => void };

/** A wheel at rest this long lets go, as a lifted finger does. */
const WHEEL_REST_MS = 160;
const KEYS = new Set(["ArrowUp", "PageUp", "Home"]);
/** Marks <html> while a pull is possible: catalog.css stops the browser's own overscroll (pull-to-refresh). */
const PULL_ATTR = "data-pull";
/** The springs' `Animation.id` (tools/motion.cjs counts `pull-` as the site's own motion). */
const PULL_ID = "pull-spring";

/** The stretch for `raw` px of pull: one to one at first, then resisting, never past `PULL.max`. */
export const rubber = (raw: number) =>
  raw <= 0 ? 0 : PULL.max * (1 - Math.exp(-raw / PULL.max));

/**
 * A damped spring from 0 to 1 as CSS `linear()` stops: it overshoots by about an eighth and settles. Damping
 * 0.55 of critical, settled to 1% at the end.
 */
export function springStops(steps = 40) {
  const zeta = 0.55;
  const omega = 4.6 / zeta;
  const damped = omega * Math.sqrt(1 - zeta * zeta);
  const stops: number[] = [];
  for (let i = 0; i <= steps; i++) {
    const t = i / steps;
    const x =
      i === steps
        ? 1
        : 1 -
          Math.exp(-zeta * omega * t) *
            (Math.cos(damped * t) +
              ((zeta * omega) / damped) * Math.sin(damped * t));
    stops.push(Math.round(x * 1000) / 1000);
  }
  return stops;
}

let springEase: string | undefined;

/** `els` spring from `from` to `to` px down, overshooting once, and hold there until cancelled; none under reduced motion. */
function springTo(els: HTMLElement[], from: number, to: number) {
  if (prefersReducedMotion()) return [];
  springEase ??= CSS.supports("transition-timing-function", "linear(0, 1)")
    ? `linear(${springStops().join(", ")})`
    : EASE;
  return els.map((el) =>
    el.animate([{ translate: `0 ${from}px` }, { translate: `0 ${to}px` }], {
      id: PULL_ID,
      duration: PULL.duration,
      easing: springEase,
      fill: "forwards",
    }),
  );
}

/** `els` spring from `from` px back to rest; each animation removes itself at the end. */
function springBack(els: HTMLElement[], from: number) {
  const running = springTo(els, from, 0);
  for (const a of running)
    a.finished.then(
      () => a.cancel(),
      () => {},
    );
  return running;
}

/**
 * Whether a wheel or touch at `target` moves the page itself: not inside a dialog or popover (a modal keeps the
 * page's scroll offset under it), nor inside a box that can still scroll up (the filter rail, a list).
 */
const onPage = (target: EventTarget | null) => {
  for (
    let el = target instanceof Element ? target : null;
    el && el !== document.body;
    el = el.parentElement
  ) {
    if (el.matches("dialog, [role=dialog], [popover]") || el.scrollTop > 0)
      return false;
  }
  return true;
};

const linePx = (e: WheelEvent) =>
  e.deltaMode === WheelEvent.DOM_DELTA_LINE
    ? e.deltaY * 16
    : e.deltaMode === WheelEvent.DOM_DELTA_PAGE
      ? e.deltaY * innerHeight
      : e.deltaY;

export function PullPrev({
  first,
  loader,
  keep,
  parts,
  control,
  onPhase,
}: {
  /** the earliest page read: a pull reads the one before it */
  first: number;
  loader: PageLoader;
  keep: KeepFn;
  /** everything the results draw, stretched as one */
  parts: RefObject<HTMLElement | null>[];
  control: RefObject<PullControl | null>;
  onPhase: (phase: PullPhase) => void;
}) {
  const latest = useRef({ loadPrev: loader.loadPrev, keep, parts, onPhase });
  /** a pull's page read in flight, until it lands or fails */
  const busy = useRef(false);
  /** the stretch's springs; `holding` while they hold the results down for a read in flight */
  const running = useRef<Animation[]>([]);
  const holding = useRef(false);
  const enabled = first > 1;

  const els = () =>
    latest.current.parts
      .map((r) => r.current)
      .filter((el): el is HTMLElement => !!el);

  useLayoutEffect(() => {
    latest.current = { loadPrev: loader.loadPrev, keep, parts, onPhase };
    // the page above landed, the grid holding its anchor where the hold put it: the hold turns into scroll
    control.current = {
      settle: () => {
        if (!busy.current) return;
        busy.current = false;
        latest.current.onPhase("idle");
        if (!holding.current) return;
        holding.current = false;
        for (const a of running.current) a.cancel();
        const scrolled = Math.min(scrollY, PULL.hold);
        if (scrolled > 0) scrollBy(0, -scrolled);
        running.current =
          PULL.hold > scrolled ? springBack(els(), PULL.hold - scrolled) : [];
      },
    };
  });
  useEffect(
    () => () => {
      control.current = null;
    },
    [control],
  );

  // biome-ignore lint/correctness/useExhaustiveDependencies: reads the latest loader and parts through refs
  useEffect(() => {
    if (!enabled) return;
    const html = document.documentElement;
    html.setAttribute(PULL_ATTR, "");
    const phase = (p: PullPhase) => latest.current.onPhase(p);
    let raw = 0;
    let shown = 0;
    let armed = false;
    let touchY: number | null = null;
    let rest = 0;

    const draw = (px: number) => {
      const value = px > 0 && !prefersReducedMotion() ? `0 ${px}px` : "";
      for (const el of els()) el.style.translate = value;
    };
    const stretch = () => {
      shown = rubber(raw);
      draw(shown);
      if (armed !== shown >= PULL.arm) {
        armed = !armed;
        phase(armed ? "armed" : "idle");
      }
    };
    const begin = () => {
      for (const a of running.current) a.cancel();
      running.current = [];
    };

    const load = (from: number) => {
      busy.current = true;
      phase("loading");
      draw(0);
      for (const a of running.current) a.cancel();
      running.current = springTo(els(), from, PULL.hold);
      holding.current = running.current.length > 0;
      const ready = Promise.all(
        running.current.map((a) => a.finished.catch(() => {})),
      );
      const { loadPrev, keep } = latest.current;
      loadPrev(keep, ready).then((outcome) => {
        if (outcome === "landed") return;
        busy.current = false;
        // a read dropped for a rebase the other way did not fail: the next pull reads the new pool
        phase(outcome === "failed" ? "failed" : "idle");
        if (!holding.current) return;
        holding.current = false;
        for (const a of running.current) a.cancel();
        running.current = springBack(els(), PULL.hold);
      });
    };

    const release = () => {
      clearTimeout(rest);
      rest = 0;
      touchY = null;
      const from = shown;
      raw = 0;
      shown = 0;
      armed = false;
      if (from >= PULL.arm) return load(from);
      draw(0);
      if (from > 0) running.current = springBack(els(), from);
    };

    const onWheel = (e: WheelEvent) => {
      // a wheel the strip or a Carousel took for itself (avatar-strip.tsx) is not a pull
      if (busy.current || e.ctrlKey || e.defaultPrevented) return;
      const dy = linePx(e);
      if (raw === 0) {
        if (dy >= 0 || scrollY > 0 || !onPage(e.target)) return;
        begin();
      }
      raw = Math.max(0, raw - dy);
      stretch();
      clearTimeout(rest);
      rest = raw > 0 ? window.setTimeout(release, WHEEL_REST_MS) : 0;
    };
    const onTouchStart = (e: TouchEvent) => {
      touchY =
        !busy.current &&
        e.touches.length === 1 &&
        scrollY <= 0 &&
        onPage(e.target)
          ? e.touches[0].clientY
          : null;
      if (touchY !== null) begin();
    };
    const onTouchMove = (e: TouchEvent) => {
      if (touchY === null) return;
      const dy = e.touches[0].clientY - touchY;
      if (raw === 0 && dy <= 0) {
        // a scroll down the results, not a pull
        touchY = null;
        return;
      }
      raw = Math.max(0, dy);
      stretch();
    };
    const onTouchEnd = () => {
      if (touchY !== null) release();
    };
    const onKey = (e: KeyboardEvent) => {
      if (
        busy.current ||
        e.defaultPrevented ||
        e.altKey ||
        e.ctrlKey ||
        e.metaKey ||
        e.shiftKey ||
        !KEYS.has(e.key) ||
        scrollY > 0
      )
        return;
      const target = e.target as Node;
      if (target !== document.body && !els().some((el) => el.contains(target)))
        return;
      begin();
      load(0);
    };

    addEventListener("wheel", onWheel, { passive: true });
    addEventListener("touchstart", onTouchStart, { passive: true });
    addEventListener("touchmove", onTouchMove, { passive: true });
    addEventListener("touchend", onTouchEnd, { passive: true });
    addEventListener("touchcancel", onTouchEnd, { passive: true });
    addEventListener("keydown", onKey);
    return () => {
      clearTimeout(rest);
      html.removeAttribute(PULL_ATTR);
      removeEventListener("wheel", onWheel);
      removeEventListener("touchstart", onTouchStart);
      removeEventListener("touchmove", onTouchMove);
      removeEventListener("touchend", onTouchEnd);
      removeEventListener("touchcancel", onTouchEnd);
      removeEventListener("keydown", onKey);
      if (raw > 0) draw(0);
    };
  }, [enabled]);

  return null;
}
