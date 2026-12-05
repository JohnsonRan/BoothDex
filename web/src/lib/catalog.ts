// Types and helpers for the public catalogue. Filter state lives in the URL, in the names of the API's version 1
// (docs/openapi.yaml): a list repeats its name.

// Item and search types come from the Rust API (generated, see api-types.ts).
import type { ItemResponse, Recognition } from "./api-types";

export type Avatar = {
  slug: string;
  en: string;
  ja?: string | null;
  ko?: string | null;
  image_url?: string | null;
  item_count?: number;
};
export type Category = {
  slug: string;
  en: string;
  ja?: string;
  ko?: string;
  /** AI-translated; null until the localize job has run */
  zh?: string | null;
  mode?: string;
  children: Category[];
};

/** Taxonomy label in the interface language. Chinese falls back to English until the AI translation exists. */
export const localName = (
  c: { en: string; ja?: string | null; ko?: string | null; zh?: string | null },
  ui: string,
) =>
  (ui === "zh" ? c.zh : ui === "ja" ? c.ja : ui === "ko" ? c.ko : c.en) || c.en;

/** Smart tag label: Chinese when translated, otherwise the original display name. */
export const tagName = (
  t: { display: string; display_zh?: string | null },
  ui: string,
) => (ui === "zh" && t.display_zh) || t.display;

export const FEATURES = {
  quest: "Quest",
  ma: "MA",
  liltoon: "lilToon",
  poiyomi: "Poiyomi",
  vrcfury: "VRCFury",
} as const;
export type Feature = keyof typeof FEATURES;

type Size = "48x48" | "72x72_a2_g5" | "300x300_a2_g5" | "620x620" | "orig";

// The proxy's answers are immutable for a year, so the address names the format: the same paths once answered
// with WebP, and a cache still holding that copy must not answer for the AVIF.
// The browser loads images from our own origin only: a URL no proxy route serves becomes "", the no-image state.
const proxied = (u: string, size: Size) => {
  if (u.startsWith(PXIMG))
    return `/img/b/${size}/${u.slice(PXIMG.length)}?format=avif`;
  const factory = u.match(FACTORY);
  // pixiv Factory has no resize variants: imgproxy scales the drawing down to the size itself
  return factory
    ? `/img/f/${size}/${factory[1]}/${factory[2]}?format=avif`
    : "";
};
const PXIMG = "https://booth.pximg.net/";
const FACTORY =
  /^https:\/\/factory\.pixiv\.net\/files\/uploads\/i\/conceptual_drawing\/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\/([\w-]{1,120}\.png)$/;

/**
 * Proxied, AVIF-encoded image URL: Booth (booth.pximg.net) and pixiv Factory images; delisted items fall back to
 * our archived copies (WebP). Any other URL gives "". The RSS feed repeats this rule as `image_path` in
 * `crates/api/src/rss.rs`: change one, change the other.
 */
export function imgUrl(
  it: Pick<ItemResponse, "booth_images" | "media">,
  i = 0,
  size: Size = "300x300_a2_g5",
): string {
  const b = it.booth_images?.[i];
  if (b) return proxied(b, size);
  const m = it.media?.[i];
  return m && ARCHIVED.test(m) ? imageSrc(m) : "";
}
const ARCHIVED = /\/booth\/([0-9a-f]{40})\.webp$/;
// shop icons come already sized: https://booth.pximg.net/c/48x48/users/{user}/icon_image/{file}
const ICON =
  /^https:\/\/booth\.pximg\.net\/c\/([^/]+)\/users\/(\d+)\/icon_image\/([^/?#]+)$/;
// BOOTH's static images, such as the icon of a shop that has none
const ASSET =
  /^https:\/\/asset\.booth\.pm\/assets\/([\w-]{1,120}\.(?:png|jpe?g|gif))$/;
/**
 * Avatar thumbnails and shop icons: Booth, BOOTH asset and pixiv Factory images through our proxy, VRCatalogue CDN
 * links (gone) from our archive. Any other URL gives "".
 */
export function imageSrc(
  u: string | null | undefined,
  size: Size = "72x72_a2_g5",
): string {
  if (!u) return "";
  const sha = u.match(ARCHIVED)?.[1];
  if (sha) return `/img/v/${sha}.webp`;
  const icon = u.match(ICON);
  if (icon) return `/img/u/${icon[1]}/${icon[2]}/${icon[3]}?format=avif`;
  const asset = u.match(ASSET);
  if (asset) return `/img/a/${asset[1]}?format=avif`;
  // a sized Booth path other than a shop icon has no proxy route
  if (u.startsWith(`${PXIMG}c/`)) return "";
  return proxied(u, size);
}
export const imageCount = (it: Pick<ItemResponse, "booth_images" | "media">) =>
  Math.max(it.booth_images?.length ?? 0, it.media?.length ?? 0);

export const priceOf = (it: Pick<ItemResponse, "smart_price" | "price_jpy">) =>
  it.smart_price ?? it.price_jpy;
export const isNew = (it: Pick<ItemResponse, "published_at">) =>
  !!it.published_at && Date.now() - Date.parse(it.published_at) < 7 * 864e5;
/** Avatar name for the interface language; Chinese UI uses the Japanese name, as the community does. */
export const avatarName = (a: Avatar, ui: string = "ja") =>
  ui === "en" ? a.en : ui === "ko" ? a.ko || a.en : a.ja || a.en;

// ---------- filter state <-> URL ----------

export const RANGES = ["7d", "30d", "90d", "1y"] as const;
type Range = (typeof RANGES)[number] | "";

export type Filters = {
  /** items, avatar bodies (API kind=avatar), the signed-in user's favourites, personalized recommendations, or recently viewed (site only) */
  view: "items" | "avatars" | "favourites" | "recent" | "for-you";
  q: string;
  /** the query's words as typed (API typo=false): none is read as the model it misspells */
  noTypo: boolean;
  /** the query's words alone (API expand=false): not also searched as the BOOTH tags that translate them */
  noExpand: boolean;
  /** the avatars the items fit, slugs joined by `+` (avatarSlugs): one picked, or the visitor's own as one pick */
  avatar: string;
  sc: string;
  features: Feature[];
  author: string;
  /** smart tags to require (any) / exclude */
  tags: string[];
  extags: string[];
  adult: "safe" | "include";
  free: boolean;
  /** yen; 0 = no bound */
  pmin: number;
  pmax: number;
  range: Range;
  /** avatars view only */
  gender: "" | "female" | "male";
  asup: "supported" | "all";
  sort: "trending" | "newest" | "likes" | "price";
  dir: "asc" | "desc";
};
export const DEFAULT_FILTERS: Filters = {
  view: "items",
  q: "",
  noTypo: false,
  noExpand: false,
  avatar: "",
  sc: "",
  features: [],
  author: "",
  tags: [],
  extags: [],
  adult: "safe",
  free: false,
  pmin: 0,
  pmax: 0,
  range: "",
  gender: "",
  asup: "supported",
  sort: "trending",
  dir: "desc",
};

/** localStorage key of the avatar filter this browser picked last (filter-url.tsx), which a bare visit restores. */
export const MY_AVATAR = "myAvatar";

/** Request header carrying the home page's raw query string (proxy.ts): a link in the old format (old-link.ts) can
 *  only be read from it. */
export const RAW_QUERY_HEADER = "x-raw-query";

/** The views the address names with `view`; avatar bodies are `kind=avatar`, as in the API. */
const VIEW_NAMES = {
  favourites: "favorites",
  "for-you": "recommendations",
  recent: "recent",
} as const;

/** Reads filters from a page address's query, in the API's version 1 names (docs/openapi.yaml): a list repeats its
 *  name, and a name read once takes its first value. */
export function parseFilters(search: string): Filters {
  const p = new URLSearchParams(search);
  const one = (k: string) => p.get(k) ?? "";
  const list = (k: string, max = 10) =>
    p
      .getAll(k)
      .map((v) => v.trim())
      .filter(Boolean)
      .slice(0, max);
  const num = (k: string) => Math.max(0, Number.parseInt(one(k), 10) || 0);
  const view = (Object.keys(VIEW_NAMES) as (keyof typeof VIEW_NAMES)[]).find(
    (v) => VIEW_NAMES[v] === one("view"),
  );
  const sort = one("sort");
  const gender = one("gender");
  return {
    view: view ?? (one("kind") === "avatar" ? "avatars" : "items"),
    tags: list("tag"),
    extags: list("exclude_tag"),
    free: one("free") === "true",
    pmin: num("price_min"),
    pmax: num("price_max"),
    range: RANGES.find((r) => r === one("published_within")) ?? "",
    gender: gender === "female" || gender === "male" ? gender : "",
    asup: one("avatar_support") === "all" ? "all" : "supported",
    q: one("q"),
    noTypo: one("typo") === "false",
    noExpand: one("expand") === "false",
    avatar: joinAvatars(list("avatar", 50)),
    sc: list("category")[0] ?? "",
    features: list("feature").filter((f): f is Feature => f in FEATURES),
    author: one("shop"),
    adult: one("content_rating") === "all" ? "include" : "safe",
    sort:
      (["trending", "newest", "likes", "price"] as const).find(
        (s) => s === sort,
      ) ?? "trending",
    dir: one("order") === "asc" ? "asc" : "desc",
  };
}

/** The page address's query (defaults omitted), which is also the query of `GET /api/v1/items` that a saved search
 *  keeps: the API ignores `view`. */
export function filtersToQuery(f: Filters): string {
  const p = new URLSearchParams();
  if (f.view === "avatars") p.append("kind", "avatar");
  else if (f.view !== "items") p.append("view", VIEW_NAMES[f.view]);
  if (f.q) p.append("q", f.q);
  if (f.q && f.noTypo) p.append("typo", "false");
  if (f.q && f.noExpand) p.append("expand", "false");
  for (const slug of avatarSlugs(f.avatar)) p.append("avatar", slug);
  if (f.sc) p.append("category", f.sc);
  for (const x of f.features) p.append("feature", x);
  if (f.author) p.append("shop", f.author);
  for (const x of f.tags) p.append("tag", x);
  for (const x of f.extags) p.append("exclude_tag", x);
  if (f.adult !== "safe") p.append("content_rating", "all");
  if (f.free) p.append("free", "true");
  if (!f.free && f.pmin > 0) p.append("price_min", String(f.pmin));
  if (!f.free && f.pmax > 0) p.append("price_max", String(f.pmax));
  if (f.range) p.append("published_within", f.range);
  if (f.view === "avatars" && f.gender) p.append("gender", f.gender);
  if (f.view === "avatars" && f.asup !== "supported")
    p.append("avatar_support", f.asup);
  if (f.sort !== "trending") p.append("sort", f.sort);
  if (f.dir !== "desc") p.append("order", f.dir);
  return p.toString();
}

/** The filters after a change: a search, shop or avatar picked in the recent view leaves it, as on master; words
 *  the visitor changed read misspelt model names and are searched in translation again, while a model picked out of
 *  the query (selectAvatar) leaves the rest searched as before. */
export function patched(f: Filters, patch: Partial<Filters>): Filters {
  const view = f.view === "recent" && !patch.view && { view: "items" as const };
  const fresh = patch.q !== undefined &&
    patch.q !== f.q &&
    patch.avatar === undefined && { noTypo: false, noExpand: false };
  return { ...f, ...view, ...fresh, ...patch };
}

/** The API route that searches `f`'s view (the recent view searches nothing). */
export function searchPath(f: Filters) {
  return f.view === "favourites"
    ? "/api/v1/me/favorites"
    : f.view === "for-you"
      ? "/api/v1/me/recommendations"
      : "/api/v1/items";
}

/** The API query for one page of `f`, for `searchPath` and its facets. The default order is the route's own: a text
 *  search by relevance, the rest by trending, the favourites newest favourite first, the recommendations
 *  recommended first. */
export function searchQuery(f: Filters, page: number, perPage = 30) {
  const view = f.view === "avatars" ? f.view : "items";
  return [filtersToQuery({ ...f, view }), `page=${page}`, `per_page=${perPage}`]
    .filter(Boolean)
    .join("&");
}

/** The query's words, each a token in the search field: a quoted phrase stays one word. */
export const queryWords = (q: string) => q.match(/"[^"]*"?|[^\s"]+/g) ?? [];

/**
 * The search field's tokens for `words` (`queryWords`): a word each, but the words of a mark (a model or category
 * the search read them as) one token together, when they stand together in the query; a mark whose words do not
 * ("short mao hair": the category's "short hair") marks nothing. The caller drops the marks of an earlier query
 * before calling (filter-bar.tsx), so `marks` is empty or the current query's.
 */
export function markTokens<M extends { words: string[] }>(
  words: string[],
  marks: M[],
) {
  const starts = new Map<number, M>();
  const taken = new Set<number>();
  for (const m of marks) {
    const n = m.words.length;
    const at = words.findIndex(
      (_, i) =>
        n > 0 &&
        m.words.every((w, k) => words[i + k] === w && !taken.has(i + k)),
    );
    if (at < 0) continue;
    starts.set(at, m);
    for (let k = 0; k < n; k++) taken.add(at + k);
  }
  const out: { label: string; mark?: M }[] = [];
  for (let i = 0; i < words.length; ) {
    const mark = starts.get(i);
    const n = mark?.words.length ?? 1;
    out.push({ label: words.slice(i, i + n).join(" "), mark });
    i += n;
  }
  return out;
}

/** The slugs of the avatar filter (`Filters.avatar`); an avatar slug has no `+`. */
export const avatarSlugs = (avatar: string) =>
  avatar.split("+").filter(Boolean);
export const joinAvatars = (slugs: string[]) => slugs.join("+");

/** Explicit and query-recognized models are both active constraints, so the strip shows both. */
export function selectedAvatars(avatar: string, marks: Recognition[]) {
  return new Set(
    [
      ...avatarSlugs(avatar),
      ...marks.filter((m) => m.kind === "avatar").map((m) => m.slug),
    ].filter(Boolean),
  );
}

/** A picker replaces query models with one explicit filter, keeping all non-model search terms. */
export function selectAvatar(q: string, avatar: string, marks: Recognition[]) {
  const models = marks
    .filter((m) => m.kind === "avatar" && m.words.length)
    .map((m) => m.words.map((w) => w.toLowerCase()));
  if (!models.length) return { avatar, q };
  const words = queryWords(q);
  const rest: string[] = [];
  for (let i = 0; i < words.length; ) {
    const model = models.find((name) =>
      name.every((w, k) => words[i + k]?.toLowerCase() === w),
    );
    if (model) i += model.length;
    else rest.push(words[i++]);
  }
  return { avatar, q: rest.join(" ") };
}

/**
 * The width in rem the search field's tokens take for `q` (catalog/search/search-suggest.tsx), so the field grows with
 * the query, the plain field before them as wide already. Measured on the field's `sm` tokens: a token is 1.85rem
 * besides its text, 0.25rem apart; a Latin letter about 0.32rem, a kana or kanji 0.75rem. 6rem: the search
 * icon, the clear button and the paddings, and 1rem for a mark's picture (`markTokens`), which arrives with the
 * answer: the field keeps its width then (a model's token is 1rem wider, a category's words one token, narrower).
 */
export function searchWidth(q: string) {
  let rem = 6;
  for (const w of queryWords(q)) {
    rem += 2.1;
    for (const c of w) rem += (c.codePointAt(0) ?? 0) >= 0x2e80 ? 0.75 : 0.32;
  }
  return Math.round(rem * 10) / 10;
}

/** What "clear" resets: every filter, while the view, query, shop, avatar and sort stay. */
export const FILTER_RESET: Partial<Filters> = {
  sc: "",
  features: [],
  adult: "safe",
  tags: [],
  extags: [],
  free: false,
  pmin: 0,
  pmax: 0,
  range: "",
  gender: "",
  asup: "supported",
};

/** Number of filters set, for the filter button's count. */
export const activeFilterCount = (f: Filters) =>
  (f.sc ? 1 : 0) +
  f.features.length +
  (f.adult !== "safe" ? 1 : 0) +
  f.tags.length +
  f.extags.length +
  (f.free || f.pmin || f.pmax ? 1 : 0) +
  (f.range ? 1 : 0) +
  (f.view === "avatars" && f.gender ? 1 : 0) +
  (f.view === "avatars" && f.asup !== "supported" ? 1 : 0);
