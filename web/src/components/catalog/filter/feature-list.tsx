"use client";
// The features as a CheckboxList with the search's counts, applied on each check: the rail's section
// (filter-rail.tsx) and the row's features clause (feature-clause.tsx), whose popup loads it after the page.

import {
  CheckboxList,
  CheckboxListItem,
} from "@astryxdesign/core/CheckboxList";
import { useUi } from "@/components/providers";
import { FEATURES, type Feature } from "@/lib/catalog";
import { Count } from "./facet-count";

export function FeatureList({
  value,
  counts,
  onChange,
  width,
}: {
  value: Feature[];
  /** the search's count per feature, null until it answers */
  counts: Record<string, number> | null;
  onChange: (next: Feature[]) => void;
  width?: string;
}) {
  const { t } = useUi();
  return (
    <CheckboxList
      label={t("filter.features")}
      isLabelHidden
      density="compact"
      width={width}
      value={value}
      onChange={(v) => onChange(v as Feature[])}
    >
      {(Object.keys(FEATURES) as Feature[]).map((x) => (
        <CheckboxListItem
          key={x}
          value={x}
          label={FEATURES[x]}
          endContent={<Count n={counts ? (counts[x] ?? 0) : null} />}
        />
      ))}
    </CheckboxList>
  );
}
