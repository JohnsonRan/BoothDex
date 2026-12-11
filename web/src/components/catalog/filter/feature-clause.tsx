"use client";
// The features clause: a ComplexSelector, as the price and tag clauses are, whose popup is the rail's feature list
// applied on each check. A MultiSelector drew it before, and its code was in the home page's first load although
// most visitors never open the clause; with the filters at the side the row's clauses are not even shown. The
// list's code loads after the page (lib/lazy).

import { ComplexSelector } from "@astryxdesign/core/ComplexSelector";
import { useEffect } from "react";
import { useUi } from "@/components/providers";
import type { Feature } from "@/lib/catalog";
import { Lazy, lazySurface, preloadWhenIdle } from "@/lib/lazy";
import { CONTROL_SIZE, EDITOR_WIDTH, FILTER_FILL } from "./filter-style";
import { useFilterUrl } from "./filter-url";

const FeatureList = lazySurface(() =>
  import("./feature-list").then((m) => m.FeatureList),
);

/** `label`: the set clause's text (clause-text.ts); undefined while unset, so the trigger shows the field. */
export function FeatureClause({
  label,
  counts,
}: {
  label?: string;
  counts: Record<string, number> | null;
}) {
  const { t } = useUi();
  const { filters: f, apply } = useFilterUrl();
  useEffect(() => preloadWhenIdle(FeatureList.preload), []);
  return (
    <ComplexSelector<Feature[]>
      label={t("filter.features")}
      isLabelHidden
      placeholder={t("filter.features")}
      triggerLabel={label}
      size={CONTROL_SIZE}
      value={f.features}
      onChange={(features) => apply({ features })}
      controlStyle={label ? FILTER_FILL : undefined}
    >
      {(v, onChange, _close, state) =>
        state.isOpen && (
          <Lazy
            surface={FeatureList}
            value={v}
            counts={counts}
            onChange={onChange}
            width={EDITOR_WIDTH}
          />
        )
      }
    </ComplexSelector>
  );
}
