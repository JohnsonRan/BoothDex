// Links to the catalogue from before API version 1 used the VRCatalogue query format: list values joined by a
// literal "+" (a "+" inside a value is "%2B") and names such as `avatars`, `authors` and `v`. The home page reads
// such a link once and sends the visitor on to the same search in today's form (home-screen.tsx), so links shared
// or bookmarked before then keep working.

import {
  DEFAULT_FILTERS,
  FEATURES,
  type Feature,
  type Filters,
  filtersToQuery,
  joinAvatars,
  RANGES,
} from "./catalog";
import { pageQuery } from "./result-pages";

/** Names only the old format has, and the old values of the names both have. */
const OLD_NAMES =
  /^(v|xl|avatars|sc|if|authors|tags|extags|adult|pmin|pmax|range|asup|dir|sem)$/;
const OLD_VALUES = new Set(["typo=0", "free=1"]);

function decodePart(part: string): string {
  try {
    return decodeURIComponent(part);
  } catch {
    return part;
  }
}

/** The raw pairs of an old query, first occurrence of a name only, its value split on a literal "+". */
function oldPairs(search: string) {
  const raw = new Map<string, string[]>();
  for (const pair of search.replace(/^\?/, "").split("&").filter(Boolean)) {
    const [k, v = ""] = pair.split("=");
    const key = decodePart(k);
    if (raw.has(key)) continue;
    raw.set(key, v.split("+").map(decodePart).filter(Boolean));
  }
  return raw;
}

/** The filters an old query meant, read as the site read it then. */
export function parseOldFilters(search: string): Filters {
  const raw = oldPairs(search);
  const one = (k: string) => raw.get(k)?.join(" ") ?? "";
  const num = (k: string) => Math.max(0, Number.parseInt(one(k), 10) || 0);
  const sort = one("sort");
  const v = one("v");
  const gender = one("gender");
  return {
    ...DEFAULT_FILTERS,
    view:
      v === "favourites" || v === "avatars" || v === "recent" || v === "for-you"
        ? v
        : "items",
    tags: (raw.get("tags") ?? []).slice(0, 10),
    extags: (raw.get("extags") ?? []).slice(0, 10),
    free: one("free") === "1",
    pmin: num("pmin"),
    pmax: num("pmax"),
    range: RANGES.find((r) => r === one("range")) ?? "",
    gender: gender === "female" || gender === "male" ? gender : "",
    asup: one("asup") === "all" ? "all" : "supported",
    q: one("q"),
    noTypo: one("typo") === "0",
    noExpand: one("xl") === "0",
    avatar: joinAvatars(raw.get("avatars") ?? []),
    sc: raw.get("sc")?.[0] ?? "",
    features: (raw.get("if") ?? []).filter((f): f is Feature => f in FEATURES),
    author: one("authors"),
    adult: one("adult") === "include" ? "include" : "safe",
    sort:
      (["trending", "newest", "likes", "price"] as const).find(
        (s) => s === sort,
      ) ?? "trending",
    dir: one("dir") === "asc" ? "asc" : "desc",
  };
}

/** Today's query for an old one, with its page, `sem=0` and open item; null when `search` is not an old query. */
export function movedQuery(search: string): string | null {
  const pairs = search.replace(/^\?/, "").split("&").filter(Boolean);
  const old = pairs.some(
    (p) => OLD_NAMES.test(decodePart(p.split("=")[0])) || OLD_VALUES.has(p),
  );
  if (!old) return null;
  const raw = oldPairs(search);
  const page = Math.max(
    1,
    Number.parseInt(raw.get("page")?.[0] ?? "", 10) || 1,
  );
  const item = raw.get("item")?.[0];
  const sem = raw.get("sem")?.[0] === "0";
  return [
    pageQuery(filtersToQuery(parseOldFilters(search)), page, sem),
    // the old home page searched page 1 by words alone too; today's address says so only after page 1
    page === 1 && sem && "semantic=false",
    item && `item=${encodeURIComponent(item)}`,
  ]
    .filter(Boolean)
    .join("&");
}
