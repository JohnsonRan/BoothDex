"use client";
// One page of the results grid (result-pages.tsx) as live tiles, or as 1–3 block spans while collapsed far from view.

import { GridSpan } from "@astryxdesign/core/Grid";
import type { CSSProperties } from "react";
import { blockParts, type Page } from "@/lib/result-pages";
import { FIRST_TILES, type Tile } from "./item-tile";
import { Tiles } from "./tiles";

// a silhouette in the first column, out of the flow and unseen, measured for the collapsed blocks' mask
export const PROBE: CSSProperties = {
  position: "absolute",
  gridArea: "1 / 1 / 2 / 2",
  insetInline: 0,
  insetBlockStart: 0,
  visibility: "hidden",
};

/** 1–3 block spans standing in for a collapsed page: lead cells, whole rows, tail cells. */
export function PageBlockBox({
  lead,
  rows,
  tail,
}: ReturnType<typeof blockParts>) {
  const box = (columns: number | "full", n: number) => (
    <GridSpan
      columns={columns}
      aria-hidden
      className="page-box"
      style={{
        blockSize:
          n === 1
            ? "var(--_tile-h)"
            : `calc(var(--_pitch) * ${n - 1} + var(--_tile-h))`,
      }}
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

/** Renders live tiles for one page, or collapsed placeholder blocks when far from the viewport. */
export function PageSlot({
  entry,
  startIndex,
  serverPage,
  cols,
  favLabel,
}: {
  entry: Page<Tile>;
  startIndex: number;
  serverPage: number;
  cols: number;
  favLabel: string;
}) {
  if (entry.collapsed) {
    return (
      <PageBlockBox {...blockParts(startIndex, entry.tiles.length, cols)} />
    );
  }
  return (
    <Tiles
      tiles={entry.tiles}
      from={entry.n === serverPage ? 0 : FIRST_TILES}
      markViewed
      favLabel={favLabel}
    />
  );
}
