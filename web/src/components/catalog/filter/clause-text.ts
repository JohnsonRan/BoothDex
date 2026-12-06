// The words of the filter row: what a set clause's closed trigger reads (table-filter template: a selector
// "field is value", `renderValue` page.tsx:3250-3252; a multi-selector its first value and a count, :3315-3319; the
// Quote range "field low – high", `quoteLabel` :2493-2499) and what a saved search's summary lists
// (`filterTokenLabel`, :1268-1289). One source for both, so a saved search describes itself as the row did.

import {
  avatarSlugs,
  FEATURES,
  type Filters,
  filtersToQuery,
} from "@/lib/catalog";
import type { MessageKey } from "@/lib/messages";
import type { Translate } from "@/lib/settings-core";

/** Display names the URL does not carry: slug → name in the interface language. */
export type ClauseNames = {
  categories: [string, string][];
  avatars: [string, string][];
  /** the tags in the current URL; others show their slug */
  tags: Record<string, string>;
};

export type ClauseKey =
  | "author"
  | "sc"
  | "gender"
  | "avatar"
  | "adult"
  | "price"
  | "range"
  | "features"
  | "tags";

/** What clearing each clause sets: the filter row's clears and the empty state's suggestions (results.tsx). */
export const CLAUSE_CLEAR: Record<ClauseKey, Partial<Filters>> = {
  author: { author: "" },
  sc: { sc: "" },
  gender: { gender: "" },
  avatar: { avatar: "" },
  adult: { adult: "safe" },
  price: { free: false, pmin: 0, pmax: 0 },
  range: { range: "" },
  features: { features: [] },
  tags: { tags: [], extags: [] },
};

/** The sorts the view control offers: URL sort and direction, and the label. */
export const SORTS = [
  ["trending", "desc", "sort.trending"],
  ["newest", "desc", "sort.newest"],
  ["likes", "desc", "sort.likes"],
  ["price", "asc", "sort.priceAsc"],
  ["price", "desc", "sort.priceDesc"],
] as const satisfies readonly [Filters["sort"], Filters["dir"], MessageKey][];

/** The sort's label; the default order is the favourites' newest favourite first, else a text search's relevance or For
 *  you's recommendation (see searchQuery). */
export const sortLabel = (f: Filters, t: Translate, key = sortKey(f)) =>
  t(
    key === "sort.trending"
      ? f.view === "favourites"
        ? "sort.favourited"
        : f.q
          ? "sort.relevant"
          : f.view === "for-you"
            ? "sort.recommended"
            : key
      : key,
  );

/** The current sort's message key, which also names it in the sort menu. */
export const sortKey = (f: Filters) =>
  (SORTS.find(([s, d]) => s === f.sort && (s !== "price" || d === f.dir)) ??
    SORTS[0])[2];

const yen = (v: number) => `¥${v.toLocaleString("en")}`;

/** The price presets in yen, [min, max] with 0 for no bound, as Booth items are usually priced (the price editor and
 *  the rail offer them). */
export const PRICE_PRESETS: [number, number][] = [
  [0, 500],
  [500, 1500],
  [1500, 3000],
  [3000, 0],
];
export const presetKey = ([lo, hi]: [number, number]) => `${lo}-${hi}`;
/** A typed amount in yen: its digits, 0 for none. */
export const digits = (v: string) =>
  Number.parseInt(v.replace(/\D/g, ""), 10) || 0;

/** "¥500–1,500", "¥3,000+", "≤ ¥500", or "" for no bound. */
export function priceText({ pmin, pmax }: { pmin: number; pmax: number }) {
  if (pmin && pmax) return `${yen(pmin)}–${pmax.toLocaleString("en")}`;
  if (pmin) return `${yen(pmin)}+`;
  return pmax ? `≤ ${yen(pmax)}` : "";
}

/** One name and a count, as the template's multi-selectors (page.tsx:3315-3319): "A, +2". */
const firstAndCount = (names: string[]) =>
  names.length > 1 ? `${names[0]}, +${names.length - 1}` : (names[0] ?? "");

/** The selected values of the two multi-value fields, as names; tags excluded carry a minus. */
const multiValues = (f: Filters, names: ClauseNames) => {
  const tag = (slug: string) => names.tags[slug] ?? slug;
  return {
    features: f.features.map((x) => FEATURES[x]),
    tags: [...f.tags.map(tag), ...f.extags.map((x) => `−${tag(x)}`)],
  };
};

/** The trigger text of every set clause, keyed by field. */
export function clauseTexts(
  f: Filters,
  names: ClauseNames,
  t: Translate,
): Partial<Record<ClauseKey, string>> {
  const clause = (field: MessageKey, value: string) =>
    t("filter.clause", { field: t(field), value });
  const name = (list: [string, string][], slug: string) =>
    list.find(([s]) => s === slug)?.[1] ?? slug;
  const multi = multiValues(f, names);
  const out: Partial<Record<ClauseKey, string>> = {};
  if (f.author) out.author = f.author;
  if (f.view === "avatars" && f.gender)
    out.gender = clause("filter.gender", t(`filter.${f.gender}`));
  if (f.view !== "avatars" && f.sc)
    out.sc = clause("filter.categories", name(names.categories, f.sc));
  const avatars = avatarSlugs(f.avatar);
  if (avatars.length)
    out.avatar = clause(
      "filter.avatar",
      avatars.length > 1
        ? t("filter.avatarCount", { count: avatars.length })
        : name(names.avatars, avatars[0]),
    );
  if (f.adult === "include")
    out.adult = clause("filter.rating", t("filter.all"));
  // free is a value; a bound reads as its comparison, as the Quote range does
  if (f.free) out.price = clause("filter.price", t("price.free"));
  else if (f.pmin || f.pmax)
    out.price = t("filter.compare", {
      field: t("filter.price"),
      value: f.pmin && !f.pmax ? `≥ ${yen(f.pmin)}` : priceText(f),
    });
  if (f.range) out.range = clause("filter.time", t(`range.${f.range}`));
  if (multi.features.length) out.features = firstAndCount(multi.features);
  if (multi.tags.length) out.tags = firstAndCount(multi.tags);
  return out;
}

/** What the empty state can drop (results.tsx): a clause of the row, or the avatar-body view (`view`). */
export type WiderKey = ClauseKey | "view";

/** What dropping each sets: a clause's clear, or the items view in place of the avatar bodies. */
export const WIDER_CLEAR: Record<WiderKey, Partial<Filters>> = {
  ...CLAUSE_CLEAR,
  view: { view: "items" },
};

/** A search one clause wider than the current one: the clause dropped, its text, and how many items it finds. */
export type Wider = { key: WiderKey; label: string; count: number };

const paramNames = (f: Filters) =>
  new Set(
    filtersToQuery(f)
      .split("&")
      .map((kv) => kv.split("=")[0]),
  );

/** Each set clause the row shows, then the avatar-body view, with the search parameters that dropping it removes:
 *  the search's `without=` groups. */
export function clauseParams(f: Filters): [WiderKey, string[]][] {
  const has = paramNames(f);
  // as `clauseTexts`: the category belongs to the items view, the gender to the avatars view
  const hidden: ClauseKey = f.view === "avatars" ? "sc" : "gender";
  const keys: WiderKey[] = (Object.keys(CLAUSE_CLEAR) as ClauseKey[]).filter(
    (key) => key !== hidden,
  );
  if (f.view === "avatars") keys.push("view");
  return keys.flatMap((key) => {
    const left = paramNames({ ...f, ...WIDER_CLEAR[key] });
    const gone = [...has].filter((name) => !left.has(name));
    return gone.length ? [[key, gone] as [WiderKey, string[]]] : [];
  });
}

/** The row's set clauses, and the avatar-body view, with what the search finds without each (`counts`: the answer to
 *  `clauseParams`' groups, in their order), those that find something, the most items first; ties keep the row's
 *  order. */
export function widerSearches(
  f: Filters,
  names: ClauseNames,
  t: Translate,
  counts: readonly number[],
): Wider[] {
  const byKey = new Map(clauseParams(f).map(([key], i) => [key, counts[i]]));
  const labels: Partial<Record<WiderKey, string>> = clauseTexts(f, names, t);
  if (f.view === "avatars") labels.view = t("view.avatars");
  return (Object.entries(labels) as [WiderKey, string][])
    .map(([key, label]) => ({ key, label, count: byKey.get(key) ?? 0 }))
    .filter((w) => w.count > 0)
    .sort((a, b) => b.count - a.count);
}

/** A search's conditions as the summary's tokens: the text query, the pressed presets, then the clauses. */
export function summaryTokens(
  f: Filters,
  names: ClauseNames,
  t: Translate,
): string[] {
  const { features, tags, ...clauses } = clauseTexts(f, names, t);
  const multi = multiValues(f, names);
  // a multi-value clause names its field here, where it stands without its trigger
  const includes = (field: MessageKey, values: string[]) =>
    values.length > 0 &&
    t("filter.includes", { field: t(field), value: firstAndCount(values) });
  return [
    f.q && t("title.search", { q: f.q }),
    f.view === "avatars" && t("view.avatars"),
    f.view === "avatars" && f.asup === "supported" && t("filter.supportedOnly"),
    ...Object.values(clauses),
    includes("filter.features", multi.features),
    includes("filter.tags", multi.tags),
  ].filter((x): x is string => !!x);
}
