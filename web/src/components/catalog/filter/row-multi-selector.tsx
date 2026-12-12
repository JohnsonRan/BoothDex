"use client";
// The filter row's MultiSelector (the features clause), whose code is fetched only where the row is shown. Beside
// the rail (filters at the side, wider than NO_RAIL_QUERY, the default) the row's clauses are hidden
// (app/filter-row.css), so the code is not fetched there. Where the row shows, it is fetched as the clause first
// renders, while the page hydrates, and later if a resize or the setting brings the row in. Every behaviour is
// MultiSelector's own; the rest of this file covers the moments before its code has arrived.
//
// - The server renders the real clause. Until the code arrives, an empty `dangerouslySetInnerHTML` with
//   `suppressHydrationWarning` makes React hydrate the holder without touching the server's markup, so nothing
//   moves. A Suspense boundary would keep it too, but the server streams a boundary's content after the row with a
//   swap script (about 1.8 KB more HTML per copy; OverflowList renders two). The holder is a plain element because
//   Astryx's components take neither prop.
// - What the visitor does to that markup is done again once the code is there: a press opens the clause, the keys
//   pressed on its trigger are replayed on MultiSelector's (arrows, Enter, type-ahead), focus moves with them, and the
//   clear (×) clears at once. Escape or leaving the clause drops what was waiting.
// - A mount with no server markup (a client navigation, the "+N" panel, a new measuring copy), a selection changed
//   since the server drew it, or code that failed to load shows a button with the clause's text in its place: busy
//   while the code loads, and a press on it loads it again and opens the clause.

import { Button } from "@astryxdesign/core/Button";
import { useMediaQuery } from "@astryxdesign/core/hooks";
import { Icon } from "@astryxdesign/core/Icon";
import type {
  MultiSelector,
  MultiSelectorProps,
} from "@astryxdesign/core/MultiSelector";
import {
  type CSSProperties,
  type FocusEvent,
  type MouseEvent,
  type PointerEvent,
  type KeyboardEvent as ReactKeyboardEvent,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useUi } from "@/components/providers";
import { lazySurface } from "@/lib/lazy";
import { NO_RAIL_QUERY, toggleStyle } from "./filter-style";

const surface = lazySurface<MultiSelectorProps>(() =>
  import("@astryxdesign/core/MultiSelector").then((m) => m.MultiSelector),
);
// The server draws the clause at once. Next compiles `typeof window` to a constant, so the browser's bundle drops
// this require and keeps only the import above.
const onServer: typeof MultiSelector | undefined =
  typeof window === "undefined"
    ? require("@astryxdesign/core/MultiSelector").MultiSelector
    : undefined;

// lays nothing out, so the clause is the row's item as before
const HOLD: CSSProperties = { display: "contents" };
// .filter-clauses > * (app/filter-row.css) matches the holder, so the clause keeps its own width here
const NO_SHRINK: CSSProperties = { flexShrink: 0 };

/** `text`: the closed trigger's text, as `formatValue` gives it or the placeholder. */
export function RowMultiSelector({
  text,
  ...props
}: MultiSelectorProps & { text: string }) {
  const { settings } = useUi();
  const narrow = useMediaQuery(NO_RAIL_QUERY);
  const isShown = settings.filters !== "side" || narrow;
  const [Loaded, setLoaded] = useState(() => {
    // Where the row shows as the page starts, the fetch starts with this first render, as the page hydrates; the
    // media query hook reads false until then, so the query is read here.
    if (
      !onServer &&
      (settings.filters !== "side" || matchMedia(NO_RAIL_QUERY).matches)
    )
      surface.preload().catch(() => {});
    return onServer ?? surface.loaded;
  });
  const [hasFailed, setHasFailed] = useState(false);
  // the server's markup is gone or no longer right: once left, it is never shown again (the holder would be empty)
  const [isStandIn, setIsStandIn] = useState(false);
  // the text the server drew: its markup is kept only while the clause still reads that
  const [heldText] = useState(text);
  if (!isStandIn && !Loaded && (hasFailed || text !== heldText))
    setIsStandIn(true);
  const [isOpenWanted, setIsOpenWanted] = useState(false);
  const keys = useRef<string[]>([]);
  const refocus = useRef(false);
  const holder = useRef<HTMLDivElement>(null);

  const load = () => {
    if (Loaded) return;
    setHasFailed(false);
    surface.preload().then(
      (c) => {
        refocus.current = !!holder.current?.contains(document.activeElement);
        setLoaded(() => c);
      },
      () => setHasFailed(true),
    );
  };
  const drop = () => {
    keys.current = [];
    setIsOpenWanted(false);
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: only the mount tells whether the server drew it
  useLayoutEffect(() => {
    if (!Loaded && !holder.current?.firstElementChild) setIsStandIn(true);
  }, []);
  // biome-ignore lint/correctness/useExhaustiveDependencies: load only sets state; it reads nothing that changes
  useEffect(() => {
    if (isShown && !Loaded) load();
  }, [isShown, Loaded]);
  useLayoutEffect(() => {
    const trigger =
      Loaded && holder.current?.querySelector<HTMLElement>('[role="combobox"]');
    if (!trigger) return;
    if (refocus.current) trigger.focus();
    refocus.current = false;
    // Two frames before each key, as typed keys come: each acts on what the one before it did (the list it opened
    // is drawn, an option is highlighted). Sent during this commit, the first key's update would wait for it.
    const queue = keys.current.splice(0);
    let frame = 0;
    const next = () => {
      frame = requestAnimationFrame(() => {
        frame = requestAnimationFrame(() => {
          const key = queue.shift();
          if (!key) return;
          trigger.dispatchEvent(
            new KeyboardEvent("keydown", { key, bubbles: true }),
          );
          next();
        });
      });
    };
    next();
    return () => cancelAnimationFrame(frame);
  }, [Loaded]);

  // the server's clear (×): the field's one button that is not its trigger
  const isClear = (target: EventTarget) => {
    const button = (target as Element).closest("button");
    return !isStandIn && !!button && button.getAttribute("role") !== "combobox";
  };
  const waiting = {
    // A press opens the clause, noted as it starts: the code may arrive before it ends and swap the control under
    // it, so no click follows.
    onPointerDown: (e: PointerEvent) => {
      if (e.button !== 0 || isClear(e.target)) return;
      setIsOpenWanted(true);
      load();
    },
    // the server's clear (×), by pointer or key: MultiSelector's would clear, so this does
    onClick: (e: MouseEvent) => {
      if (isClear(e.target)) props.onChange([]);
      load();
    },
    onKeyDown: (e: ReactKeyboardEvent) => {
      if (e.key === "Escape") return drop();
      const onTrigger =
        isStandIn || (e.target as Element).getAttribute("role") === "combobox";
      if (!onTrigger || e.key === "Tab" || e.metaKey || e.ctrlKey || e.altKey)
        return;
      // MultiSelector reads Enter and Space as keys; on this plain button they would click it
      e.preventDefault();
      keys.current.push(e.key);
      load();
    },
    onBlur: (e: FocusEvent) => {
      if (!e.currentTarget.contains(e.relatedTarget as Node | null)) drop();
    },
  };

  if (!Loaded && !isStandIn)
    return (
      <div
        key="held"
        ref={holder}
        style={HOLD}
        {...waiting}
        suppressHydrationWarning
        // biome-ignore lint/security/noDangerouslySetInnerHtml: empty, so React keeps the server's markup as it is
        dangerouslySetInnerHTML={{ __html: "" }}
      />
    );
  return (
    <div
      // a new element for each state: React does not move from inner HTML to children in place
      key={Loaded ? "loaded" : "stand-in"}
      ref={holder}
      style={HOLD}
      {...(!Loaded && waiting)}
    >
      {Loaded ? (
        <Loaded
          {...props}
          isDefaultOpen={isOpenWanted}
          // once: a later mount (the clause folding into "+N") opens closed
          onOpenChange={() => setIsOpenWanted(false)}
          containerStyle={{ ...NO_SHRINK, ...props.containerStyle }}
        />
      ) : (
        <Button
          label={text}
          aria-label={
            text === props.label ? undefined : `${props.label}: ${text}`
          }
          size={props.size}
          variant="ghost"
          isLoading={!hasFailed}
          endContent={<Icon icon="chevronDown" size="sm" color="inherit" />}
          style={{
            ...toggleStyle(props.value.length > 0),
            ...NO_SHRINK,
            ...props.controlStyle,
          }}
        />
      )}
    </div>
  );
}
