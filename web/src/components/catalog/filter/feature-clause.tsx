"use client";
// The features clause: a ComplexSelector, as the price and tag clauses are, whose popup is the rail's feature list
// applied on each check. A MultiSelector drew it before, and its code was in the home page's first load although
// most visitors never open the clause. The list is imported, not loaded after the page: the default rail
// (filters at the side) already brings its code, so a lazy copy was fetched twice there, and it left the popup
// empty until it arrived.

import { ComplexSelector } from "@astryxdesign/core/ComplexSelector";
import { useUi } from "@/components/providers";
import type { Feature } from "@/lib/catalog";
import { FeatureList } from "./feature-list";
import { CONTROL_SIZE, EDITOR_WIDTH, FILTER_FILL } from "./filter-style";
import { useFilterUrl } from "./filter-url";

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
          <FeatureList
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
