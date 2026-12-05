import { expect, test } from "bun:test";
import { parseFilters } from "@/lib/catalog";
import { activeSaved, type Saved, savedQuery } from "./saved-searches";

const saved = (id: number, query: string, legacy_query?: string): Saved => ({
  id,
  name: `n${id}`,
  query,
  feed_url: legacy_query ? null : `http://site/api/v1/items/feed?${query}`,
  ...(legacy_query ? { legacy_query } : {}),
});

test("a search is saved as its items view, and the avatar view stays one", () => {
  expect(savedQuery(parseFilters("view=favorites&tag=a&tag=b"))).toBe(
    "tag=a&tag=b",
  );
  expect(savedQuery(parseFilters("kind=avatar&gender=female"))).toBe(
    "kind=avatar&gender=female",
  );
});

test("the page shows the saved search with its query; one saved in the old format never matches", () => {
  const f = parseFilters("q=hat&tag=a");
  expect(activeSaved(null, f)).toBeUndefined();
  // an unreadable old search has an empty query, as the bare page has
  const legacy = saved(1, "", "q=%FF");
  expect(activeSaved([legacy], parseFilters(""))).toBeUndefined();
  const match = saved(2, "q=hat&tag=a");
  expect(activeSaved([legacy, saved(3, "q=hat"), match], f)).toBe(match);
});
