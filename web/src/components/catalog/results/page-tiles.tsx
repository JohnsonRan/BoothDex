"use client";
// One page of the results grid (result-pages.tsx) as live tiles, or as 1–3 block spans while collapsed far from view
// or unread.

import { GridSpan } from "@astryxdesign/core/Grid";
import { VStack } from "@astryxdesign/core/Stack";
import type { CSSProperties, ReactNode } from "react";
import { RefreshFailed } from "@/components/catalog/refresh";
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

/**
 * 1–3 block spans standing in for a collapsed or unread page: lead cells, whole rows, tail cells. A `notice` takes
 * the place of the largest of them at the same size, so nothing around it moves.
 */
export function PageBlockBox({
  lead,
  rows,
  tail,
  notice,
}: ReturnType<typeof blockParts> & { notice?: ReactNode }) {
  const at = rows ? 1 : lead >= tail ? 0 : 2;
  const box = (part: number, columns: number | "full", n: number) => {
    const shown = notice && part === at;
    return (
      <GridSpan
        columns={columns}
        aria-hidden={!shown}
        className={shown ? undefined : "page-box"}
        style={{
          blockSize:
            n === 1
              ? "var(--_tile-h)"
              : `calc(var(--_pitch) * ${n - 1} + var(--_tile-h))`,
        }}
      >
        {shown && (
          <VStack height="100%" vAlign="center">
            {notice}
          </VStack>
        )}
      </GridSpan>
    );
  };
  return (
    <>
      {lead > 0 && box(0, lead, 1)}
      {rows > 0 && box(1, "full", rows)}
      {tail > 0 && box(2, tail, 1)}
    </>
  );
}

/**
 * Renders live tiles for one page, or placeholder blocks while it is far from the viewport or unread; a failed read
 * of an unread page puts a retry notice in its blocks.
 */
export function PageSlot({
  entry,
  startIndex,
  serverPage,
  cols,
  pageSize,
  favLabel,
  failed,
  onRetry,
}: {
  entry: Page<Tile>;
  startIndex: number;
  serverPage: number;
  cols: number;
  pageSize: number;
  favLabel: string;
  failed: boolean;
  onRetry: () => void;
}) {
  if (entry.unread) {
    return (
      <PageBlockBox
        {...blockParts(startIndex, pageSize, cols)}
        notice={failed && <RefreshFailed starting={false} onRetry={onRetry} />}
      />
    );
  }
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
