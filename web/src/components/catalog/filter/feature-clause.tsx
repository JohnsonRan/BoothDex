"use client";

import { Selector } from "@astryxdesign/core/Selector";
import { StackItem } from "@astryxdesign/core/Stack";
import { useEffect, useRef, useState } from "react";
import { useUi } from "@/components/providers";
import { useToast } from "@/components/toasts";
import { FEATURES, type Feature } from "@/lib/catalog";
import { CLAUSE_CLEAR } from "./clause-text";
import { CONTROL_SIZE, FILTER_FILL } from "./filter-style";
import { useFilterUrl } from "./filter-url";

const loadFeatures = () => import("@astryxdesign/core/MultiSelector");
type Picker = Awaited<ReturnType<typeof loadFeatures>>["MultiSelector"];

// OverflowList measures the closed trigger even when the rail or the overflow sheet hides it.
// Selector shares its chrome and clear action without loading the multi-select list.
export function FeatureClause({
  text,
  count,
}: {
  text?: string;
  count: (feature: Feature) => string | undefined;
}) {
  const { filters, apply } = useFilterUrl();
  const { t } = useUi();
  const toast = useToast();
  const label = t("filter.features");
  const trigger = useRef<HTMLButtonElement>(null);
  const picker = useRef<HTMLElement>(null);
  const [pending, setPending] = useState<Event>();
  const [Picker, setPicker] = useState<Picker>();

  useEffect(() => {
    if (!pending) return;
    let cancelled = false;
    loadFeatures().then(
      ({ MultiSelector }) => {
        if (!cancelled) setPicker(() => MultiSelector);
      },
      () => {
        if (cancelled) return;
        setPending(undefined);
        toast({ type: "error", body: t("list.loadFailed") });
      },
    );
    return () => {
      cancelled = true;
    };
  }, [pending, toast, t]);

  // Replaying the opening key preserves typeahead and which option ArrowUp highlights.
  useEffect(() => {
    if (!Picker || !pending || !picker.current) return;
    // As in useLateMenu, the list's own mount effects must finish first.
    const button = picker.current;
    button.focus({ preventScroll: true });
    const timer = setTimeout(() => {
      if (document.activeElement === button) button.dispatchEvent(pending);
      setPending(undefined);
    });
    return () => clearTimeout(timer);
  }, [Picker, pending]);

  const shared = {
    label,
    isLabelHidden: true,
    placeholder: label,
    size: CONTROL_SIZE,
    hasClear: true,
    controlStyle: text ? FILTER_FILL : undefined,
  } as const;
  if (Picker)
    return (
      <Picker
        {...shared}
        ref={picker}
        triggerDisplay="labels"
        formatValue={() => text ?? ""}
        options={(Object.keys(FEATURES) as Feature[]).map((x) => ({
          value: x,
          label: FEATURES[x],
          description: count(x),
        }))}
        value={filters.features}
        onChange={(v) => apply({ features: v as Feature[] })}
      />
    );
  // Selector handles opening keys before its own onKeyDown prop. Capture on the field so the
  // chevron opens the picker too, but the separate clear button works without a download.
  return (
    <StackItem
      onClickCapture={(e) => {
        const button = (e.target as Element).closest("button");
        if (button && button !== trigger.current) return;
        e.stopPropagation();
        trigger.current?.focus({ preventScroll: true });
        setPending(
          new MouseEvent("click", { bubbles: true, detail: e.detail }),
        );
      }}
      onKeyDownCapture={(e) => {
        if (e.target !== trigger.current) return;
        if (e.key === "Escape") setPending(undefined);
        if (
          e.ctrlKey ||
          e.metaKey ||
          (e.key.length !== 1 &&
            !["ArrowUp", "ArrowDown", "Enter"].includes(e.key))
        )
          return;
        e.preventDefault();
        e.stopPropagation();
        setPending(new KeyboardEvent("keydown", { bubbles: true, key: e.key }));
      }}
      onBlurCapture={() => setPending(undefined)}
    >
      <Selector
        {...shared}
        ref={trigger}
        isLoading={!!pending}
        options={text ? [text] : []}
        value={text ?? null}
        onChange={() => apply(CLAUSE_CLEAR.features)}
      />
    </StackItem>
  );
}
