"use client";
// The filter row's MultiSelector (the features clause), whose code loads only where the row is shown. Beside the
// rail (filters at the side, wider than NO_RAIL_QUERY, the default) the row's clauses are hidden
// (app/filter-row.css), so the code is not fetched there; with the filters in the row, or at 1024 px and below, it
// is fetched as the page hydrates, and later if a resize or the setting brings the row in.
//
// The server renders the real clause. Until the code arrives, the browser keeps that markup as it is: an empty
// `dangerouslySetInnerHTML` with `suppressHydrationWarning` makes React hydrate the holder without touching what
// the server put in it. A Suspense boundary would do the same, but the server streams a boundary's content after
// the row with a script to swap it in (about 1.8 KB more HTML per copy; OverflowList renders two). Once loaded,
// the same markup is drawn by MultiSelector itself, so nothing moves, and every behaviour is MultiSelector's own.

import { useMediaQuery } from "@astryxdesign/core/hooks";
import type {
  MultiSelector,
  MultiSelectorProps,
} from "@astryxdesign/core/MultiSelector";
import { type CSSProperties, useEffect, useRef, useState } from "react";
import { useUi } from "@/components/providers";
import { lazySurface } from "@/lib/lazy";
import { NO_RAIL_QUERY } from "./filter-style";

type Component = typeof MultiSelector;

const surface = lazySurface<MultiSelectorProps>(() =>
  import("@astryxdesign/core/MultiSelector").then((m) => m.MultiSelector),
);
// The server draws the clause at once. Next compiles `typeof window` to a constant, so the browser's bundle drops
// this require and keeps only the import above.
const onServer: Component | undefined =
  typeof window === "undefined"
    ? require("@astryxdesign/core/MultiSelector").MultiSelector
    : undefined;

// lays nothing out, so the clause is the row's item as before
const HOLD: CSSProperties = { display: "contents" };
// .filter-clauses > * (app/filter-row.css) now matches the holder, so the clause keeps its own width here
const NO_SHRINK: CSSProperties = { flexShrink: 0 };

export function RowMultiSelector(props: MultiSelectorProps) {
  const { settings } = useUi();
  const narrow = useMediaQuery(NO_RAIL_QUERY);
  const isShown = settings.filters !== "side" || narrow;
  const [Loaded, setLoaded] = useState(() => onServer ?? surface.loaded);
  // a press on the server's trigger before the code arrives opens the clause once it does
  const [isOpenWanted, setIsOpenWanted] = useState(false);
  const holder = useRef<HTMLDivElement>(null);
  // focus on the server's trigger moves to MultiSelector's when it replaces it
  const refocus = useRef(false);
  const load = () =>
    surface.preload().then(
      (c) => {
        refocus.current = !!holder.current?.contains(document.activeElement);
        setLoaded(() => c);
      },
      () => {},
    );
  // biome-ignore lint/correctness/useExhaustiveDependencies: load only sets state; it reads nothing that changes
  useEffect(() => {
    if (isShown && !Loaded) load();
  }, [isShown, Loaded]);

  if (Loaded)
    return (
      <div style={HOLD}>
        <Loaded
          {...props}
          ref={(trigger: HTMLElement | null) => {
            if (trigger && refocus.current) {
              refocus.current = false;
              trigger.focus();
            }
          }}
          isDefaultOpen={isOpenWanted || props.isDefaultOpen}
          onOpenChange={(isOpen) => {
            // once: a later mount (the clause folding into "+N") opens closed
            setIsOpenWanted(false);
            props.onOpenChange?.(isOpen);
          }}
          containerStyle={{ ...NO_SHRINK, ...props.containerStyle }}
        />
      </div>
    );
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: the listeners only fetch the code and note a press on the server's trigger, which keeps its role
    // biome-ignore lint/a11y/useKeyWithClickEvents: Enter and Space on that trigger, a button, arrive as this click
    <div
      ref={holder}
      style={HOLD}
      suppressHydrationWarning
      // biome-ignore lint/security/noDangerouslySetInnerHtml: empty, so React keeps the server's markup as it is
      dangerouslySetInnerHTML={{ __html: "" }}
      // a failed fetch is tried again when the visitor reaches for the clause
      onPointerEnter={load}
      onFocus={load}
      onClick={(e) => {
        if ((e.target as Element).closest('[role="combobox"]'))
          setIsOpenWanted(true);
        load();
      }}
    />
  );
}
