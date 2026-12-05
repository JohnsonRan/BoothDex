import { describe, expect, test } from "bun:test";
import { DEFAULT_FILTERS, filtersToQuery, parseFilters } from "@/lib/catalog";
import { translator } from "@/lib/dictionaries";
import {
  CLAUSE_CLEAR,
  type ClauseKey,
  type ClauseNames,
  clauseParams,
  clauseTexts,
  priceText,
  sortLabel,
  summaryTokens,
  widerSearches,
} from "./clause-text";

describe("priceText", () => {
  test("both bounds, lower only, upper only, none", () => {
    expect(priceText({ pmin: 500, pmax: 1500 })).toBe("¥500–1,500");
    expect(priceText({ pmin: 3000, pmax: 0 })).toBe("¥3,000+");
    expect(priceText({ pmin: 0, pmax: 500 })).toBe("≤ ¥500");
    expect(priceText({ pmin: 0, pmax: 0 })).toBe("");
  });
});

const names: ClauseNames = {
  categories: [["avatar", "Avatars"]],
  avatars: [["manuka", "マヌカ"]],
  tags: { "hair--short": "Short hair" },
};
const t = translator("en");

describe("clauseTexts", () => {
  test("nothing set reads as no clauses", () => {
    expect(clauseTexts(DEFAULT_FILTERS, names, t)).toEqual({});
  });
  test("set clauses read as the template's triggers, with display names", () => {
    const f = parseFilters(
      "category=avatar&avatar=manuka&content_rating=all&price_min=500&published_within=7d&feature=quest&feature=ma&tag=hair--short&exclude_tag=nsfw",
    );
    expect(clauseTexts(f, names, t)).toEqual({
      sc: "Categories is Avatars",
      avatar: "Avatar is マヌカ",
      adult: "Content rating is Everything",
      price: "Price ≥ ¥500",
      range: "Published is Past 7 days",
      features: "Quest, +1",
      tags: "Short hair, +1",
    });
  });
  test("the avatar view has gender instead of category", () => {
    const f = parseFilters("kind=avatar&gender=female&category=avatar");
    expect(clauseTexts(f, names, t)).toEqual({ gender: "Gender is Female" });
  });
});

describe("wider searches", () => {
  const f = parseFilters(
    "q=cat&shop=shop&category=avatar&avatar=manuka&content_rating=all&free=true&published_within=7d&feature=quest&tag=hair--short&exclude_tag=nsfw",
  );
  test("clearing a clause sets defaults the search query leaves out", () => {
    for (const patch of Object.values(CLAUSE_CLEAR))
      expect(filtersToQuery({ ...DEFAULT_FILTERS, ...patch })).toBe("");
  });
  test("each set clause names the parameters that clearing it alone removes", () => {
    const all = clauseTexts(f, names, t);
    const params = clauseParams(f);
    expect(params.map(([key]): string => key)).toEqual(Object.keys(all));
    expect(Object.fromEntries(params)).toEqual({
      author: ["shop"],
      sc: ["category"],
      avatar: ["avatar"],
      adult: ["content_rating"],
      price: ["free"],
      range: ["published_within"],
      features: ["feature"],
      tags: ["tag", "exclude_tag"],
    });
    for (const [key] of params) {
      const { [key]: _, ...rest } = all;
      expect(clauseTexts({ ...f, ...CLAUSE_CLEAR[key] }, names, t)).toEqual(
        rest,
      );
    }
    expect(clauseParams(parseFilters("price_min=500&price_max=900"))).toEqual([
      ["price", ["price_min", "price_max"]],
    ]);
    expect(clauseParams(parseFilters("q=cat"))).toEqual([]);
    // a clause the row hides for this view takes no group: the API answers at most 8
    for (const query of [
      "kind=avatar&avatar=manuka&category=hair&gender=female&shop=a&content_rating=all&free=true&published_within=7d&feature=quest&tag=t",
      "category=hair&gender=female&shop=a",
    ]) {
      const g = parseFilters(query);
      expect(clauseParams(g).map(([key]): string => key)).toEqual(
        Object.keys(clauseTexts(g, names, t)),
      );
    }
  });
  test("counts pair with the clauses; none found is left out, the most first", () => {
    const g = parseFilters(
      "category=avatar&price_min=500&published_within=7d&feature=quest",
    );
    const w = (key: ClauseKey, label: string, count: number) => ({
      key,
      label,
      count,
    });
    expect(widerSearches(g, names, t, [3, 0, 40, 3])).toEqual([
      w("range", "Published is Past 7 days", 40),
      w("sc", "Categories is Avatars", 3),
      w("features", "Quest", 3),
    ]);
    expect(widerSearches(g, names, t, [])).toEqual([]);
  });
});

describe("summaryTokens", () => {
  test("query, presets and clauses in row order", () => {
    const f = parseFilters("kind=avatar&q=cat&free=true");
    expect(summaryTokens(f, names, t)).toEqual([
      "Search cat",
      "Avatar bodies",
      "Known avatars only",
      "Price is Free",
    ]);
  });
  test("multi-value clauses name their field; an upper bound reads as its comparison", () => {
    const f = parseFilters("price_max=500&feature=quest&tag=hair--short");
    expect(summaryTokens(f, names, t)).toEqual([
      "Price ≤ ¥500",
      "Features include Quest",
      "Tags include Short hair",
    ]);
  });
});

describe("sortLabel", () => {
  test("a text search's default order is relevance and For you's is recommended", () => {
    expect(sortLabel(parseFilters("q=cat"), t)).toBe("Relevance");
    expect(sortLabel(parseFilters("view=recommendations"), t)).toBe(
      "Recommended",
    );
    expect(sortLabel(parseFilters("view=recommendations&q=hair"), t)).toBe(
      "Relevance",
    );
    expect(sortLabel(parseFilters("view=recommendations&sort=newest"), t)).toBe(
      "Newest",
    );
    // the favourites come newest favourite first, a text search among them too
    expect(sortLabel(parseFilters("view=favorites"), t)).toBe(
      "Recently favourited",
    );
    expect(sortLabel(parseFilters("view=favorites&q=hair"), t)).toBe(
      "Recently favourited",
    );
    expect(sortLabel(parseFilters("view=favorites&sort=likes"), t)).toBe(
      "Most likes",
    );
    expect(sortLabel(parseFilters("sort=price&order=asc"), t)).toBe(
      "Price: low to high",
    );
  });
});
