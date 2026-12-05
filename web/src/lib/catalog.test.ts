import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Recognition } from "./api-types";
import {
  activeFilterCount,
  DEFAULT_FILTERS,
  FILTER_RESET,
  filtersToQuery,
  imageSrc,
  imgUrl,
  markTokens,
  parseFilters,
  patched,
  priceOf,
  queryWords,
  searchPath,
  searchQuery,
  searchWidth,
  selectAvatar,
  selectedAvatars,
} from "./catalog";
import { withPage } from "./result-pages";

test("filters round-trip through the version 1 names, a list repeating its name", () => {
  const f = {
    ...DEFAULT_FILTERS,
    q: "gothic dress",
    avatar: "manuka",
    features: ["ma" as const, "liltoon" as const],
    author: "Ameli 3",
    adult: "include" as const,
  };
  const q = filtersToQuery(f);
  expect(q).toBe(
    "q=gothic+dress&avatar=manuka&feature=ma&feature=liltoon&shop=Ameli+3&content_rating=all",
  );
  expect(parseFilters(`?${q}`)).toEqual(f);
});

test("a tag with a space or a plus stays one tag, two tags stay two", () => {
  const f = { ...DEFAULT_FILTERS, tags: ["long hair", "C++"] };
  const q = filtersToQuery(f);
  expect(q).toBe("tag=long+hair&tag=C%2B%2B");
  expect(parseFilters(`?${q}`)).toEqual(f);
  expect(parseFilters("?tag=long%20hair").tags).toEqual(["long hair"]);
  expect(parseFilters("?tag=long&tag=hair").tags).toEqual(["long", "hair"]);
});

test("new filters round-trip", () => {
  const f = {
    ...DEFAULT_FILTERS,
    tags: ["clothing", "hair"],
    extags: ["weapon"],
    pmin: 500,
    pmax: 3000,
    range: "30d" as const,
  };
  const q = filtersToQuery(f);
  expect(q).toBe(
    "tag=clothing&tag=hair&exclude_tag=weapon&price_min=500&price_max=3000&published_within=30d",
  );
  expect(parseFilters(q)).toEqual(f);
  // free wins over a price range; avatar-only fields are dropped outside the avatars view
  expect(filtersToQuery({ ...f, free: true, gender: "female" })).toBe(
    "tag=clothing&tag=hair&exclude_tag=weapon&free=true&published_within=30d",
  );
  const avatars = {
    ...DEFAULT_FILTERS,
    view: "avatars" as const,
    gender: "female" as const,
    asup: "all" as const,
  };
  expect(filtersToQuery(avatars)).toBe(
    "kind=avatar&gender=female&avatar_support=all",
  );
  expect(parseFilters(filtersToQuery(avatars))).toEqual(avatars);
  expect(parseFilters("?price_min=-5&published_within=2y&gender=x")).toEqual(
    DEFAULT_FILTERS,
  );
});

test("the personal views round-trip under their version 1 names", () => {
  const f = {
    ...DEFAULT_FILTERS,
    view: "favourites" as const,
    sort: "newest" as const,
  };
  expect(filtersToQuery(f)).toBe("view=favorites&sort=newest");
  expect(parseFilters("?view=favorites&sort=newest")).toEqual(f);

  const fy = {
    ...DEFAULT_FILTERS,
    view: "for-you" as const,
    avatar: "shinano",
    free: true,
  };
  expect(filtersToQuery(fy)).toBe(
    "view=recommendations&avatar=shinano&free=true",
  );
  expect(parseFilters(`?${filtersToQuery(fy)}`)).toEqual(fy);
  expect(parseFilters("?view=recent").view).toBe("recent");
  // the old names are old-link.ts's to read
  expect(parseFilters("?v=favourites").view).toBe("items");
});

test("defaults are omitted, unknown values ignored and a single name takes its first value", () => {
  expect(filtersToQuery(DEFAULT_FILTERS)).toBe("");
  expect(
    parseFilters("?feature=ma&feature=bogus&sort=nope&content_rating=weird"),
  ).toEqual({ ...DEFAULT_FILTERS, features: ["ma"] });
  expect(parseFilters("?q=hat&q=coat&shop=A&shop=B")).toEqual({
    ...DEFAULT_FILTERS,
    q: "hat",
    author: "A",
  });
  // at most 10 of a list, 50 avatars
  const many = (name: string, n: number) =>
    Array.from({ length: n }, (_, i) => `${name}=a${i}`).join("&");
  expect(parseFilters(many("tag", 11)).tags).toHaveLength(10);
  expect(parseFilters(many("avatar", 51)).avatar.split("+")).toHaveLength(50);
});

test("malformed percent-encoding in query names or values does not throw", () => {
  expect(parseFilters("?%E0%A4%A=1&q=hat%20%E0%A4%A&tag=bad%2")).toEqual({
    ...DEFAULT_FILTERS,
    q: "hat \uFFFD%A",
    tags: ["bad%2"],
  });
  expect(parseFilters("?%")).toEqual(DEFAULT_FILTERS);
});

test("the words as typed (typo=false) round-trip with the query, and a new query drops them", () => {
  const f = { ...DEFAULT_FILTERS, q: "chifon dress", noTypo: true };
  expect(filtersToQuery(f)).toBe("q=chifon+dress&typo=false");
  expect(parseFilters("?q=chifon%20dress&typo=false")).toEqual(f);
  expect(searchQuery(f, 2)).toBe(
    "q=chifon+dress&typo=false&page=2&per_page=30",
  );
  // without a query there is nothing to take as typed
  expect(filtersToQuery({ ...DEFAULT_FILTERS, noTypo: true })).toBe("");
  expect(patched(f, { tags: ["dress"] }).noTypo).toBe(true);
  expect(patched(f, { q: "chifon dress" }).noTypo).toBe(true);
  expect(patched(f, { q: "chifon skirt" }).noTypo).toBe(false);
  // a model picked out of the query leaves the other words as typed
  const both = { ...f, q: "shinano chifon dress" };
  const marks = [
    {
      kind: "avatar" as const,
      slug: "shinano",
      words: ["shinano"],
      typo: false,
    },
  ];
  const picked = patched(both, selectAvatar(both.q, "shinano", marks));
  expect(filtersToQuery(picked)).toBe(
    "q=chifon+dress&typo=false&avatar=shinano",
  );
  expect(patched({ ...f, view: "recent" }, { q: "a" }).view).toBe("items");
});

test("the words alone (expand=false) survive a click, a new tab, a reload and later pages, with typo=false too", () => {
  const f = { ...DEFAULT_FILTERS, q: "skirt", free: true };
  // a plain click applies the patch, and a new tab opens the address of the same change (SearchInstead)
  const alone = patched(f, { noExpand: true });
  expect(filtersToQuery(alone)).toBe("q=skirt&expand=false&free=true");
  // a reload reads it back, and later pages ask the API for it
  expect(parseFilters(`?${filtersToQuery(alone)}`)).toEqual(alone);
  expect(searchQuery(alone, 2)).toBe(
    "q=skirt&expand=false&free=true&page=2&per_page=30",
  );
  expect(withPage(`?${filtersToQuery(alone)}`, 3, true)).toBe(
    "?q=skirt&expand=false&free=true&page=3&semantic=false",
  );
  // with the words as typed as well, taken in either order
  const both = patched(patched(f, { noTypo: true }), { noExpand: true });
  expect(filtersToQuery(both)).toBe(
    "q=skirt&typo=false&expand=false&free=true",
  );
  expect(
    filtersToQuery(patched(patched(f, { noExpand: true }), { noTypo: true })),
  ).toBe(filtersToQuery(both));
  expect(parseFilters(`?${filtersToQuery(both)}`)).toEqual(both);
  expect(searchQuery(both, 2)).toBe(
    "q=skirt&typo=false&expand=false&free=true&page=2&per_page=30",
  );
  // without a query there is nothing to translate; new words are translated again, a filter keeps the choice
  expect(filtersToQuery({ ...DEFAULT_FILTERS, noExpand: true })).toBe("");
  expect(patched(both, { q: "dress" }).noExpand).toBe(false);
  expect(patched(both, { tags: ["dress"] }).noExpand).toBe(true);
});

test("a search asks its view's route, in the route's own default order", () => {
  // no sort: the API ranks a text search by relevance and the rest by trending
  expect(searchQuery({ ...DEFAULT_FILTERS, q: "hair" }, 2)).toBe(
    "q=hair&page=2&per_page=30",
  );
  expect(
    searchQuery({ ...DEFAULT_FILTERS, q: "hair", sort: "newest" }, 1),
  ).toBe("q=hair&sort=newest&page=1&per_page=30");
  expect(searchQuery(DEFAULT_FILTERS, 1)).toBe("page=1&per_page=30");
  expect(searchPath(DEFAULT_FILTERS)).toBe("/api/v1/items");
  const avatars = { ...DEFAULT_FILTERS, view: "avatars" as const };
  expect(searchPath(avatars)).toBe("/api/v1/items");
  expect(searchQuery(avatars, 1)).toBe("kind=avatar&page=1&per_page=30");
  // the personal views have their own routes, which take no `view`
  const favourites = { ...DEFAULT_FILTERS, view: "favourites" as const };
  expect(searchPath(favourites)).toBe("/api/v1/me/favorites");
  // newest favourite first (owner, 2026-12-04)
  expect(searchQuery(favourites, 1)).toBe("page=1&per_page=30");
  expect(searchQuery({ ...favourites, sort: "newest" }, 1)).toBe(
    "sort=newest&page=1&per_page=30",
  );
  const forYou = { ...DEFAULT_FILTERS, view: "for-you" as const };
  expect(searchPath(forYou)).toBe("/api/v1/me/recommendations");
  expect(searchQuery(forYou, 1)).toBe("page=1&per_page=30");
});

test("image URLs go through the proxy, delisted items through the archive", () => {
  expect(
    imgUrl({
      booth_images: ["https://booth.pximg.net/u/i/1/a.jpg"],
      media: [],
    }),
  ).toBe("/img/b/300x300_a2_g5/u/i/1/a.jpg?format=avif");
  expect(
    imgUrl(
      {
        booth_images: null,
        media: [`https://cdn.vrcatalogue.com/booth/${"a".repeat(40)}.webp`],
      },
      0,
    ),
  ).toBe(`/img/v/${"a".repeat(40)}.webp`);
  expect(imgUrl({ booth_images: [], media: [] })).toBe("");
});

test("prices prefer the inferred price", () => {
  expect(priceOf({ smart_price: 0, price_jpy: 500 })).toBe(0);
  expect(priceOf({ smart_price: null, price_jpy: 1200 })).toBe(1200);
  expect(priceOf({ smart_price: null, price_jpy: null })).toBeNull();
});

test("imageSrc avoids the closed VRCatalogue CDN", () => {
  const sha = "b".repeat(40);
  expect(imageSrc(`https://cdn.vrcatalogue.com/booth/${sha}.webp`)).toBe(
    `/img/v/${sha}.webp`,
  );
  expect(imageSrc("https://booth.pximg.net/u/i/1/a.jpg")).toBe(
    "/img/b/72x72_a2_g5/u/i/1/a.jpg?format=avif",
  );
  expect(imageSrc("https://booth.pximg.net/u/i/1/a.jpg", "300x300_a2_g5")).toBe(
    "/img/b/300x300_a2_g5/u/i/1/a.jpg?format=avif",
  );
  const icon = "https://booth.pximg.net/c/48x48/users/1/icon_image/x.jpg";
  expect(imageSrc(icon)).toBe("/img/u/48x48/1/x.jpg?format=avif");
  expect(imageSrc(null)).toBe("");
});

const PLACEHOLDER = `https://asset.booth.pm/assets/thumbnail_placeholder_f_150x150-${"0".repeat(64)}.png`;
const FACTORY_UUID = "04cee5a2-f70c-49f2-b9b6-4c09a6b9bb74";
const FACTORY_DIR =
  "https://factory.pixiv.net/files/uploads/i/conceptual_drawing";
const FACTORY_SAMPLE = `${FACTORY_DIR}/${FACTORY_UUID}/canvas_94032c5836.png`;
const UNSERVED = [
  "https://example.test/a.png",
  "http://booth.pximg.net/u/i/1/a.jpg",
  "https://asset.booth.pm/other/a.png",
  "https://asset.booth.pm.evil.example/assets/a.png",
  "https://asset.booth.pm/assets/a.svg",
  "https://asset.booth.pm/assets/a.png?x=1",
  "https://evil.example/https://booth.pximg.net/u/i/1/a.jpg",
];
const FACTORY_LOOKALIKES = [
  `https://factory.pixiv.net/files/uploads/i/other/${FACTORY_UUID}/a.png`,
  `${FACTORY_DIR}/${FACTORY_UUID.toUpperCase()}/a.png`,
  `${FACTORY_DIR}/not-a-uuid/a.png`,
  `${FACTORY_DIR}/${FACTORY_UUID}/x/a.png`,
  `${FACTORY_DIR}/${FACTORY_UUID}/a.jpg`,
  FACTORY_SAMPLE.replace("https:", "http:"),
  FACTORY_SAMPLE.replace("factory.pixiv.net", "factory.pixiv.net.evil.example"),
  `${FACTORY_SAMPLE}?x=1`,
];
const one = (u: string) => ({ booth_images: [u], media: [] });

test("Booth's placeholder icon goes through the proxy", () => {
  expect(imageSrc(PLACEHOLDER)).toBe(
    `/img/a/thumbnail_placeholder_f_150x150-${"0".repeat(64)}.png?format=avif`,
  );
});

test("an image no proxy route serves becomes the no-image state", () => {
  for (const u of UNSERVED) {
    expect(imageSrc(u)).toBe("");
    expect(imgUrl(one(u))).toBe("");
  }
  expect(imageSrc("https://booth.pximg.net/c/300x300_a2_g5/u/i/1/a.jpg")).toBe(
    "",
  );
});

test("pixiv Factory drawings go through the proxy, look-alikes do not", () => {
  const out = (size: string) =>
    `/img/f/${size}/${FACTORY_UUID}/canvas_94032c5836.png?format=avif`;
  expect(imgUrl(one(FACTORY_SAMPLE))).toBe(out("300x300_a2_g5"));
  expect(imgUrl(one(FACTORY_SAMPLE), 0, "orig")).toBe(out("orig"));
  expect(imageSrc(FACTORY_SAMPLE)).toBe(out("72x72_a2_g5"));
  for (const u of FACTORY_LOOKALIKES) {
    expect(imageSrc(u)).toBe("");
    expect(imgUrl(one(u))).toBe("");
  }
});

test("every image URL is the no-image state or on our /img path", () => {
  const archive = `https://cdn.vrcatalogue.com/booth/${"c".repeat(40)}.webp`;
  const inputs = [
    PLACEHOLDER,
    FACTORY_SAMPLE,
    ...UNSERVED,
    ...FACTORY_LOOKALIKES,
    "https://booth.pximg.net/c/300x300_a2_g5/u/i/1/a.jpg",
    "https://booth.pximg.net/u/i/1/a.jpg",
    "https://booth.pximg.net/c/48x48/users/1/icon_image/x.jpg",
    archive,
  ];
  const outputs = [
    imageSrc(null),
    imgUrl({ booth_images: null, media: [archive] }),
    ...inputs.flatMap((u) => [imageSrc(u), imgUrl(one(u))]),
  ];
  for (const o of outputs) expect(o === "" || o.startsWith("/img/")).toBe(true);
});

test("clearing filters keeps the view, query, shop, avatar and sort", () => {
  const f = parseFilters(
    "kind=avatar&q=hat&shop=Shop&avatar=rusk&category=hair&feature=quest&tag=a&content_rating=all&free=true&published_within=7d&gender=male&sort=newest",
  );
  expect(activeFilterCount(f)).toBe(7);
  const cleared = { ...f, ...FILTER_RESET };
  expect(activeFilterCount(cleared)).toBe(0);
  expect(filtersToQuery(cleared)).toBe(
    "kind=avatar&q=hat&avatar=rusk&shop=Shop&sort=newest",
  );
});

test("the query splits into words, a quoted phrase staying one", () => {
  expect(queryWords("  mao short  hair ")).toEqual(["mao", "short", "hair"]);
  expect(queryWords('mao "short hair" 3.0')).toEqual([
    "mao",
    '"short hair"',
    "3.0",
  ]);
  expect(queryWords('mao "short hair')).toEqual(["mao", '"short hair']);
  expect(queryWords("")).toEqual([]);
});

const shinano: Recognition = {
  kind: "avatar",
  slug: "shinano",
  words: ["shinano"],
  typo: false,
};
const longHair: Recognition = {
  kind: "category",
  slug: "hair--long",
  words: ["long", "hair"],
  typo: false,
};

test("the avatar strip selects models recognized in the query, not categories", () => {
  expect([...selectedAvatars("", [shinano, longHair])]).toEqual(["shinano"]);
  expect([...selectedAvatars("shinano", [shinano])]).toEqual(["shinano"]);
  expect([...selectedAvatars("mayo", [shinano])]).toEqual(["mayo", "shinano"]);
  expect([...selectedAvatars("", [longHair])]).toEqual([]);
});

test("picking an avatar replaces the query's model and keeps its other words", () => {
  const patch = selectAvatar("shinano long hair", "mayo", [shinano, longHair]);
  expect(patch).toEqual({ avatar: "mayo", q: "long hair" });
  expect(filtersToQuery({ ...DEFAULT_FILTERS, ...patch })).toBe(
    "q=long+hair&avatar=mayo",
  );
  expect([...selectedAvatars(patch.avatar, [])]).toEqual(["mayo"]);
});

test("All avatars or toggling off a model removes the query's model too", () => {
  expect(selectAvatar("shinano long hair", "", [shinano, longHair])).toEqual({
    avatar: "",
    q: "long hair",
  });
  expect(selectAvatar("shinano", "", [shinano])).toEqual({ avatar: "", q: "" });
});

test("avatar selection removes whole model names, including repeats and translated phrases", () => {
  const maya: Recognition = {
    kind: "avatar",
    slug: "maya",
    words: ["舞夜"],
    typo: false,
  };
  const multi: Recognition = {
    kind: "avatar",
    slug: "inaba",
    words: ["Inaba", "Kohaku"],
    typo: false,
  };
  expect(
    selectAvatar('Shinano shinano 舞夜 "long hair"', "mayo", [shinano, maya]),
  ).toEqual({ avatar: "mayo", q: '"long hair"' });
  expect(
    selectAvatar("Inaba Kohaku long hair Kohaku", "mayo", [multi]),
  ).toEqual({ avatar: "mayo", q: "long hair Kohaku" });
  expect(selectAvatar("shinano-style hair", "mayo", [shinano])).toEqual({
    avatar: "mayo",
    q: "shinano-style hair",
  });
});

test("avatar selection preserves a query without recognized models", () => {
  expect(selectAvatar('  long  "hair style" ', "mayo", [longHair])).toEqual({
    avatar: "mayo",
    q: '  long  "hair style" ',
  });
  expect(selectAvatar("", "mayo", [])).toEqual({ avatar: "mayo", q: "" });
});

test("the search field's width follows the query's words", () => {
  expect(searchWidth("")).toBe(6);
  expect(searchWidth("mao")).toBeCloseTo(9.1);
  // kana are about twice a Latin letter
  expect(searchWidth("ショート")).toBeGreaterThan(searchWidth("short"));
  expect(searchWidth("mao short")).toBeGreaterThan(searchWidth("maoshort"));
});

test("the words of a mark make one token, where they stand together", () => {
  const model = { words: ["Mao"], id: "m" };
  const category = { words: ["short", "hair"], id: "c" };
  const tokens = (q: string, marks: (typeof model)[]) =>
    markTokens(queryWords(q), marks).map((t) => [t.label, t.mark?.id]);
  expect(tokens("Mao short hair", [model, category])).toEqual([
    ["Mao", "m"],
    ["short hair", "c"],
  ]);
  // apart in the query: the category marks nothing
  expect(tokens("short Mao hair", [model, category])).toEqual([
    ["short", undefined],
    ["Mao", "m"],
    ["hair", undefined],
  ]);
  // a mark whose words the query no longer holds marks nothing (the caller drops the earlier
  // query's marks itself; this is the function's own guard)
  expect(tokens("Mao hair", [model, category])).toEqual([
    ["Mao", "m"],
    ["hair", undefined],
  ]);
  // a word marked once
  expect(tokens("Mao Mao", [model])).toEqual([
    ["Mao", "m"],
    ["Mao", undefined],
  ]);
  expect(tokens("", [model])).toEqual([]);
});

// The feed's `image_path` in crates/api/src/rss.rs reads the same file in its tests, so the two mappings stay equal.
const SHARED_CASES: {
  name: string;
  booth_images: string[] | null;
  media: string[];
  path: string | null;
}[] = JSON.parse(
  readFileSync(
    join(
      import.meta.dir,
      "../../../crates/api/tests/fixtures/feed-image-paths.json",
    ),
    "utf8",
  ),
).cases;

test("imgUrl gives the paths of the fixture shared with the RSS feed", () => {
  expect(SHARED_CASES.length).toBeGreaterThan(20);
  for (const c of SHARED_CASES)
    expect({ name: c.name, url: imgUrl(c) }).toEqual({
      name: c.name,
      url: c.path ?? "",
    });
});
