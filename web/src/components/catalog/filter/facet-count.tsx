"use client";
import { VStack } from "@astryxdesign/core/Stack";
import { Text } from "@astryxdesign/core/Text";
import type { CSSProperties } from "react";
import { useUi } from "@/components/providers";
import { LOCALES } from "@/lib/settings-core";

// the widest count a choice shows: six digits, which the catalogue (about 216,000 items, 2026-11) does not outgrow
const WIDEST = 999_999;
const SIZER: CSSProperties = {
  visibility: "hidden",
  blockSize: 0,
  overflow: "hidden",
};

/**
 * A choice's result count, once the search answers (`n` null until then). From the first paint its slot is as
 * wide as the widest count, held by an unseen flat copy, so the label beside it keeps its line breaks when the
 * count arrives or a refresh clears it: in English, a category's name grew a line and moved every section below.
 * The number goes without the count's unit ("件", "items"), as a shop's sidebar shows it: six bare digits take less
 * room than five with the unit did, so no name beside a count takes another line.
 */
export function Count({ n }: { n: number | null }) {
  const { ui } = useUi();
  const text = (v: number) => v.toLocaleString(LOCALES[ui]);
  return (
    <VStack hAlign="end">
      <Text type="supporting" hasTabularNumbers style={SIZER}>
        {text(WIDEST)}
      </Text>
      {n !== null && (
        <Text type="supporting" color="secondary" hasTabularNumbers>
          {text(n)}
        </Text>
      )}
    </VStack>
  );
}
