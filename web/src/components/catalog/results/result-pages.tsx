"use client";
// Endless results grid: server-rendered initial batch (`pageSize` 24), forward infinite scrolling, block-level
// collapse virtualization for far pages, and, when opened directly at page > 1, the pages before it above it as blocks
// read as they come near view.

import { Grid, GridSpan } from "@astryxdesign/core/Grid";
import { VStack } from "@astryxdesign/core/Stack";
import { Text } from "@astryxdesign/core/Text";
import { useRouter } from "next/navigation";
import {
  type CSSProperties,
  startTransition,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { RefreshFailed } from "@/components/catalog/refresh";
import {
  silhouetteMask,
  TileSilhouette,
} from "@/components/catalog/silhouette";
import { useUi } from "@/components/providers";
import { type Filters, searchQuery } from "@/lib/catalog";
import { ROWS } from "@/lib/motion";
import { pageStarts } from "@/lib/result-pages";
import { LOCALES, type Rates, type Settings } from "@/lib/settings-core";
import { GRID, type Tile } from "./item-tile";
import { PageSlot, PROBE } from "./page-tiles";
import { usePageLoader } from "./use-page-loader";
import { useResultScroll } from "./use-result-scroll";

type ResultPagesProps = {
  /** the page the server rendered */
  page: number;
  total: number;
  count: number;
  pageSize: number;
  /** the server's tiles of `page` */
  tiles: Tile[];
  filters: Filters;
  /** the first page went without meaning-based matches: the others are read the same way */
  lexical: boolean;
  /** server recommendation pool version for the recommendations */
  recVer?: number;
  settings: Settings;
  rates: Rates;
};

export function nextGridEpoch(
  epoch: number,
  nextPage: number,
  loadedMin: number,
  loadedMax: number,
  recoveringFromEmpty: boolean,
) {
  if (recoveringFromEmpty || nextPage < loadedMin || nextPage > loadedMax)
    return epoch + 1;
  return epoch;
}

export function ResultPages(props: ResultPagesProps) {
  const router = useRouter();
  const [empty, setEmpty] = useState(props.count === 0);
  const [prevTiles, setPrevTiles] = useState(props.tiles);
  const [prevPage, setPrevPage] = useState(props.page);
  const [loaded, setLoaded] = useState(() => ({
    min: props.page,
    max: props.page,
  }));
  const [epoch, setEpoch] = useState(0);
  if (props.tiles !== prevTiles || props.page !== prevPage) {
    const recovering = empty && props.count > 0;
    const nextEpoch = nextGridEpoch(
      epoch,
      props.page,
      loaded.min,
      loaded.max,
      recovering,
    );
    setPrevTiles(props.tiles);
    setPrevPage(props.page);
    if (nextEpoch !== epoch) {
      setEpoch(nextEpoch);
      setEmpty(props.count === 0);
      setLoaded({ min: props.page, max: props.page });
    }
  }
  const onEmpty = useCallback(() => {
    setEmpty(true);
    startTransition(() => router.refresh());
  }, [router]);
  const onRange = useCallback((min: number, max: number) => {
    setLoaded((cur) =>
      cur.min === min && cur.max === max ? cur : { min, max },
    );
  }, []);
  if (empty) return null;
  return (
    <ResultPagesGrid
      key={epoch}
      props={props}
      onEmpty={onEmpty}
      onRange={onRange}
    />
  );
}

function ResultPagesGrid({
  props,
  onEmpty,
  onRange,
}: {
  props: ResultPagesProps;
  onEmpty: () => void;
  onRange: (min: number, max: number) => void;
}) {
  const {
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
  } = props;
  const { t } = useUi();
  const [cols, setCols] = useState(1);
  const [tileMask, setMask] = useState<CSSProperties>();
  const probe = useRef<HTMLDivElement>(null);

  const loader = usePageLoader({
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
  });
  const { pages, failed, lastRequestedPage, meta, status } = loader.state;
  const hasNext = lastRequestedPage < meta.total;
  const end = hasNext ? String(lastRequestedPage) : undefined;
  const key = `${searchQuery(filters, 1, pageSize)}${lexical ? "&semantic=false" : ""}`;

  const { refs, keep } = useResultScroll(loader, {
    page,
    cols,
    key,
    lexical,
    hasNext,
    end,
    settings,
    setCols,
    setMask,
  });

  useLayoutEffect(() => {
    if (tileMask || !probe.current || !refs.grid.current) return;
    setMask(silhouetteMask(probe.current, refs.grid.current));
  });
  const favLabel = t("fav.add");
  const { lead, offsets } = pageStarts(pages, cols, pageSize);
  // a server page an unread page stands for is not loaded: going to it draws the results anew
  const firstLoaded = pages.find((q) => !q.unread)?.n ?? page;
  const lastLoaded = pages[pages.length - 1]?.n ?? page;
  useEffect(
    () => onRange(firstLoaded, lastLoaded),
    [firstLoaded, lastLoaded, onRange],
  );

  return (
    <>
      <Grid
        ref={refs.grid}
        {...ROWS}
        gap={GRID.gap}
        style={{
          ...GRID.style,
          ...tileMask,
          position: "relative",
          overflowAnchor: "none",
        }}
      >
        {lead > 0 && <GridSpan columns={lead} aria-hidden />}
        {pages.map((q, j) => (
          <PageSlot
            key={q.n}
            entry={q}
            startIndex={offsets[j]}
            serverPage={page}
            cols={cols}
            pageSize={pageSize}
            favLabel={favLabel}
            failed={failed.includes(q.n)}
            onRetry={() =>
              loader.dispatch({ type: "failed", n: q.n, failed: false })
            }
          />
        ))}
        {hasNext &&
          (status === "error" ? (
            <GridSpan columns="full">
              <RefreshFailed
                starting={false}
                onRetry={() => keep(() => loader.dispatch({ type: "retry" }))}
              />
            </GridSpan>
          ) : (
            Array.from({ length: cols }, (_, i) => (
              <TileSilhouette
                // biome-ignore lint/suspicious/noArrayIndexKey: fixed sentinel row of silhouettes
                key={`${end}-${i}`}
                ref={i === 0 ? refs.end : undefined}
              />
            ))
          ))}
        {!tileMask && <TileSilhouette ref={probe} style={PROBE} />}
      </Grid>
      {!hasNext && meta.total > 1 && (
        <VStack minHeight={56} vAlign="center" hAlign="center">
          <Text type="supporting" color="secondary">
            {t("list.allLoaded", {
              n: meta.count.toLocaleString(LOCALES[settings.ui]),
            })}
          </Text>
        </VStack>
      )}
    </>
  );
}
