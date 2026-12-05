import { expect, test } from "bun:test";
import { DEFAULT_FILTERS } from "./catalog";
import { movedQuery, parseOldFilters } from "./old-link";

test("an old link's lists split on a literal +, and an encoded + stays inside its value", () => {
  expect(
    parseOldFilters(
      "?q=gothic%20dress&avatars=manuka+rusk&if=ma+liltoon&authors=Ameli%203&adult=include",
    ),
  ).toEqual({
    ...DEFAULT_FILTERS,
    q: "gothic dress",
    avatar: "manuka+rusk",
    features: ["ma", "liltoon"],
    author: "Ameli 3",
    adult: "include",
  });
  expect(parseOldFilters("?tags=long%20hair+C%2B%2B").tags).toEqual([
    "long hair",
    "C++",
  ]);
  // the first occurrence of a name wins; a value with a malformed escape is kept as written
  expect(parseOldFilters("?tags=a&tags=b&q=hat%20%E0%A4%A")).toEqual({
    ...DEFAULT_FILTERS,
    tags: ["a"],
    q: "hat%20%E0%A4%A",
  });
});

test("an old link moves to the same search in today's names, with its page, sem=0 and open item", () => {
  expect(
    movedQuery(
      "?v=avatars&avatars=rusk+mayo&gender=male&asup=all&sort=newest&dir=asc",
    ),
  ).toBe(
    "kind=avatar&avatar=rusk&avatar=mayo&gender=male&avatar_support=all&sort=newest&order=asc",
  );
  expect(
    movedQuery(
      "?q=skirt&typo=0&xl=0&tags=a+b&extags=c&sc=hair&free=1&range=30d&page=3&sem=0&item=42",
    ),
  ).toBe(
    "q=skirt&typo=false&expand=false&category=hair&tag=a&tag=b&exclude_tag=c&free=true&published_within=30d&page=3&semantic=false&item=42",
  );
  expect(movedQuery("?pmin=500&pmax=3000")).toBe(
    "price_min=500&price_max=3000",
  );
  expect(movedQuery("?v=favourites")).toBe("view=favorites");
  expect(movedQuery("?v=for-you&authors=Shop")).toBe(
    "view=recommendations&shop=Shop",
  );
  expect(movedQuery("?v=recent")).toBe("view=recent");
  // keyword-only on page 1 as well
  expect(movedQuery("?q=skirt&sem=0")).toBe("q=skirt&semantic=false");
  // a name both formats have, with a value only the old one wrote
  expect(movedQuery("?free=1")).toBe("free=true");
  expect(movedQuery("?q=hat&typo=0")).toBe("q=hat&typo=false");
  // an old name with nothing in it still moves, to the bare page
  expect(movedQuery("?avatars=")).toBe("");
});

test("today's links and a bare page are not moved", () => {
  for (const search of [
    "",
    "?q=hat",
    "?q=hat&page=2",
    "?avatar=rusk&avatar=mayo&tag=a",
    "?view=favorites&sort=newest",
    "?kind=avatar&free=true&typo=false",
    "?item=42",
  ])
    expect(movedQuery(search)).toBeNull();
});
