"use client";
// One page of the results grid (result-pages.tsx) as its tiles, or as boxes of their heights while it is far from
// view, going from one to the other a few tiles a frame.

import { GridSpan } from "@astryxdesign/core/Grid";
import { type CSSProperties, useEffect, useRef, useState } from "react";
import { RefreshFailed } from "@/components/catalog/refresh";
import { TileSilhouette } from "@/components/catalog/silhouette";
import { boxParts, type Page } from "@/lib/result-pages";
import { FIRST_TILES, type Tile } from "./item-tile";
import { Tiles } from "./tiles";

// a silhouette in the first column, out of the flow and unseen, measured for the boxes' mask
export const PROBE: CSSProperties = {
  position: "absolute",
  gridArea: "1 / 1 / 2 / 2",
  insetInline: 0,
  insetBlockStart: 0,
  visibility: "hidden",
};

/** A page not read yet as the boxes of its cells (lib/result-pages.ts boxParts): lead cells, whole rows, tail cells. */
export function PageBoxes({ lead, rows, tail }: ReturnType<typeof boxParts>) {
  // `n` rows of tiles: a tile's height and a pitch for each row after the first (use-page-reads.ts measure)
  const box = (columns: number | "full", n: number) => (
    <GridSpan
      columns={columns}
      aria-hidden
      className="page-box"
      style={{ blockSize: `calc(var(--_pitch) * ${n - 1} + var(--_tile-h))` }}
    />
  );
  return (
    <>
      {lead > 0 && box(lead, 1)}
      {rows > 0 && box("full", rows)}
      {tail > 0 && box(tail, 1)}
    </>
  );
}

// tiles a gradual page draws or gives up a frame: four rows at six columns. Each step lays the whole grid out
// again, so twelve a frame (nine steps a page) held the main thread over 100 ms more often than the page at once
const STEP = 24;

/**
 * A page's tiles, or while it is far from view a box of each tile's height in its place. A gradual page goes from
 * one to the other STEP tiles a frame, the rest standing as boxes (one not drawn yet as tall as a measured tile,
 * `--_tile-h`): a page of 100 tiles drawn in one commit held the main thread for its style and layout, about 0.2 s
 * (over 1 s at 4x CPU), mid-fling. Only a change that moves nothing in view is gradual (Page.gradual).
 */
export function PageTiles({
  tiles,
  heights,
  gradual,
  from,
  favLabel,
}: {
  tiles: Tile[];
  heights?: number[];
  gradual: boolean;
  from: number;
  favLabel: string;
}) {
  const target = heights ? 0 : tiles.length;
  const [drawn, setDrawn] = useState(gradual ? 0 : target);
  if (!gradual && drawn !== target) setDrawn(target);
  // the heights the page last stood at, for its boxes as it is drawn again
  const last = useRef(heights);
  useEffect(() => {
    if (heights) last.current = heights;
  }, [heights]);
  useEffect(() => {
    if (drawn === target) return;
    const frame = requestAnimationFrame(() =>
      setDrawn((d) =>
        d < target ? Math.min(target, d + STEP) : Math.max(target, d - STEP),
      ),
    );
    return () => cancelAnimationFrame(frame);
  }, [drawn, target]);
  const box = heights ?? last.current;
  return (
    <>
      <Tiles
        tiles={drawn < tiles.length ? tiles.slice(0, drawn) : tiles}
        from={from}
        markViewed
        favLabel={favLabel}
      />
      {tiles.slice(drawn).map((tile, i) => (
        <GridSpan
          key={tile.id}
          aria-hidden
          className="page-box"
          style={{ blockSize: box?.[drawn + i] ?? "var(--_tile-h)" }}
        />
      ))}
    </>
  );
}

/** Renders a failed retry bar, unread placeholder boxes/silhouettes, or live tiles for one page. */
export function PageSlot({
  entry,
  serverPage,
  pageSize,
  cols,
  restoring,
  favLabel,
  onRetry,
}: {
  entry: Page<Tile>;
  serverPage: number;
  pageSize: number;
  cols: number;
  restoring: boolean;
  favLabel: string;
  onRetry: () => void;
}) {
  if (entry.failed) {
    return (
      <GridSpan columns="full">
        <RefreshFailed starting={false} onRetry={onRetry} />
      </GridSpan>
    );
  }
  if (!entry.tiles.length) {
    return entry.near ? (
      Array.from({ length: pageSize }, (_, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: a page of silhouettes
        <TileSilhouette key={i} />
      ))
    ) : (
      <PageBoxes {...boxParts(entry.n, pageSize, cols)} />
    );
  }
  return (
    <PageTiles
      tiles={entry.tiles}
      heights={entry.heights}
      gradual={!!entry.gradual && !restoring}
      from={entry.n === serverPage ? 0 : FIRST_TILES}
      favLabel={favLabel}
    />
  );
}
