// Reads for the first screen, done on the server so the HTML already carries the results and their covers.
// The Rust API is reached directly (API_ORIGIN), not through the site's /api rewrite. next/headers keeps this
// module out of client bundles.
import { cacheLife } from "next/cache";
import { cookies, headers } from "next/headers";
import type { PassOffer } from "./api";
import type {
  ItemResponse,
  RelatedResponse,
  RelatedSearch,
  SearchResponse,
} from "./api-types";
import { ASTRYX_GAPS } from "./astryx-gaps";
import {
  type Avatar,
  type Category,
  type Filters,
  filtersToQuery,
  imgUrl,
  searchQuery,
  tagName,
} from "./catalog";
import { parseRailWidth, RAIL_COOKIE } from "./rail-width";
import {
  CURRENCIES,
  parseSettings,
  type Rates,
  SETTINGS_COOKIE,
  type Settings,
} from "./settings-core";

const API_ORIGIN = process.env.API_ORIGIN ?? "http://127.0.0.1:3000";
export const PAGE_SIZE = 100;
/** How long the rate service may take before prices fall back to yen (the results wait for the rates). */
const RATES_TIMEOUT_MS = 2000;
/** How long the related searches may take before the results show without them: /api/related answers within 20 ms
 *  at p99 under load, but waits up to 2 s for a search permit while the API is busy. */
const RELATED_TIMEOUT_MS = 300;

async function getJson<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(`${API_ORIGIN}${path}`, init);
  if (!res.ok) throw new Error(`${path}: ${res.status}`, { cause: res });
  return res.json() as Promise<T>;
}

/** The visitor's settings (cookie, else Accept-Language), so the first HTML is already in their language. */
export async function readSettings(): Promise<Settings> {
  const [jar, hdrs] = await Promise.all([cookies(), headers()]);
  const raw = jar.get(SETTINGS_COOKIE)?.value;
  let decoded = raw;
  try {
    decoded = raw && decodeURIComponent(raw);
  } catch {}
  return parseSettings(decoded, hdrs.get("accept-language"));
}

/** A phone by its client hint (Chromium) or its user agent (Safari sends no hints). */
export function isPhoneHeaders(h: Headers): boolean {
  return (
    h.get("sec-ch-ua-mobile") === "?1" ||
    /\b(iPhone|Mobile)\b/.test(h.get("user-agent") ?? "")
  );
}

/** Whether the current request comes from a phone, so AppShell can pick its mobile chrome before first paint. */
export async function isPhone(): Promise<boolean> {
  return isPhoneHeaders(await headers());
}

/** The filter rail's width in rem, as the visitor last dragged it (lib/rail-width.ts). */
export async function readRailWidth(): Promise<number> {
  return parseRailWidth((await cookies()).get(RAIL_COOKIE)?.value);
}

/** "unauthorized": /api/search?v=favourites asked for a session (401); "starting": the API is still loading after a
 *  restart (503) or unreachable; "error": it is up but failed, or, with `limited`, refused the visitor by a rate
 *  limit; with `offer` too, the stricter one, which a passed check lifts. */
export type SearchOutcome =
  /** `ms`: this server's request, the API's time included (the search trace's total) */
  | { state: "ok"; result: SearchResponse; ms: number }
  | { state: "unauthorized" }
  | { state: "starting" | "error"; offer?: PassOffer; limited?: boolean };

/** The check a refused read offers (crates/api/src/limit.rs, `RateLimited`): the server cannot show it, the page can. */
export async function passOffer(e: unknown): Promise<PassOffer | undefined> {
  const res = e instanceof Error ? e.cause : undefined;
  if (!(res instanceof Response) || res.status !== 429) return undefined;
  const body = await res.json().catch(() => null);
  return body?.code === "verification_offered"
    ? { siteKey: body.site_key }
    : undefined;
}

async function apiReady(): Promise<boolean> {
  return fetch(`${API_ORIGIN}/api/health`, { cache: "no-store" }).then(
    (r) => r.ok,
    () => false,
  );
}

/** The visitor's request headers a per-visitor API call carries: the cookie (the session) and the address headers
 * the front proxy set, so the API's per-IP rate limits (client_ip in crates/limit/src/lib.rs) count the visitor,
 * not this server, which every visitor's request would otherwise share. */
const VISITOR_HEADERS = [
  "cookie",
  "x-forwarded-for",
  "x-real-ip",
  "cf-connecting-ip",
] as const;

export function visitorHeaders(from: Headers): Record<string, string> {
  return Object.fromEntries(
    VISITOR_HEADERS.flatMap((name) => {
      const value = from.get(name);
      return value ? [[name, value]] : [];
    }),
  );
}

/** Maps an API error from /api/search into a SearchOutcome (`401` asks to sign in, `429` offers a pass). */
export async function searchFailure(
  e: unknown,
  ready: () => Promise<boolean> = apiReady,
): Promise<Exclude<SearchOutcome, { state: "ok" }>> {
  const res = e instanceof Error ? e.cause : undefined;
  if (res instanceof Response) {
    if (res.status === 401) return { state: "unauthorized" };
    if (res.status === 429)
      return { state: "error", limited: true, offer: await passOffer(e) };
  }
  return { state: (await ready()) ? "error" : "starting" };
}

/**
 * One page of card-sized results. Sent with the visitor's headers: the favourites view belongs to the session.
 * `noSemantic` keeps later pages of a search that went without meaning-based matches on the same result set.
 * `without`: groups of filter parameter names; a search that finds nothing also counts what it finds without each
 * (`widerCounts`), in the same request.
 */
export async function searchItems(
  filters: Filters,
  page: number,
  noSemantic: boolean,
  without: string[][] = [],
  head?: number,
): Promise<SearchOutcome> {
  const forwarded = visitorHeaders(await headers());
  const start = performance.now();
  try {
    const result = await getJson<SearchResponse>(
      `/api/search?${searchQuery(filters, page, PAGE_SIZE)}&fields=card${head && head > 0 ? `&head=${head}` : ""}${noSemantic ? "&sem=0" : ""}${without.length ? `&without=${without.map((g) => g.join(",")).join("+")}` : ""}`,
      { cache: "no-store", headers: forwarded },
    );
    return { state: "ok", result, ms: performance.now() - start };
  } catch (e) {
    return searchFailure(e);
  }
}

/**
 * Related searches for the search `filters` describe (`/api/related`), which reads only an embedding a search already
 * stored for the query. Asked when the search matched by meaning (`semantic: "used"`), which stored it, and when it
 * found nothing, where other words help most and an earlier search may have stored it; not when the search had no
 * query or no embedding provider (`semantic: "off"`). Any failure, a rate limit or a late answer included, gives none:
 * the results show without them and no check is offered. `ui`, the visitor's language, labels the searches.
 */
export async function relatedSearches(
  outcome: Promise<SearchOutcome>,
  filters: Filters,
  forwarded: Record<string, string>,
  ui: string,
): Promise<RelatedSearch[]> {
  if (filters.view === "for-you") return [];
  const o = await outcome;
  if (o.state !== "ok") return [];
  const { count, semantic } = o.result;
  if (
    semantic !== "used" &&
    (count > 0 || semantic === "off" || semantic === "pending")
  )
    return [];
  try {
    const { searches } = await getJson<RelatedResponse>(
      `/api/related?${filtersToQuery(filters)}&hl=${ui}`,
      {
        cache: "no-store",
        headers: forwarded,
        signal: AbortSignal.timeout(RELATED_TIMEOUT_MS),
      },
    );
    return searches ?? [];
  } catch {
    return [];
  }
}

/**
 * The main image of the item a shared link opens (`?item=`), as the dialog will ask for it (item-gallery.tsx);
 * null when the item cannot be read (the dialog reports that itself). Sent with the visitor's headers, as the
 * dialog's own request for the item is.
 */
export async function itemHero(id: number): Promise<string | null> {
  try {
    const { items } = await getJson<{ items: ItemResponse[] }>(
      `/api/items?ids=${id}`,
      { cache: "no-store", headers: visitorHeaders(await headers()) },
    );
    return (items[0] && imgUrl(items[0], 0, "orig")) || null;
  } catch {
    return null;
  }
}

/** Avatar strip; the same for every visitor, so it is cached for a few minutes. */
export async function listAvatars(): Promise<Avatar[]> {
  "use cache";
  cacheLife("minutes");
  return (await getJson<{ items: Avatar[] }>("/api/avatars?limit=60")).items;
}

export async function listCategories(): Promise<Category[]> {
  "use cache";
  cacheLife("hours");
  return (await getJson<{ categories: Category[] }>("/api/categories"))
    .categories;
}

type SmartTag = { name: string; display: string; display_zh?: string | null };

/** A smart tag named in a URL, read by its name (the tags lookup also matches names); null when there is none. */
async function smartTag(name: string): Promise<SmartTag | null> {
  "use cache";
  cacheLife("hours");
  const { items } = await getJson<{ items: SmartTag[] }>(
    `/api/tags?q=${encodeURIComponent(name)}&limit=100`,
  );
  return items.find((x) => x.name === name) ?? null;
}

/** Display names of the tags in a URL, in the interface language; a tag that cannot be read keeps its name. The
 *  lookups are the server's own and not rate-limited (crates/api/src/limit.rs `own_server`). Given the visitor's
 *  `search`, they wait for it and are skipped when a rate limit refused it. A text search passes none: the frame,
 *  which needs these labels, must not wait while the query is embedded, so its lookups run at once even for a
 *  refused visitor (owner, 2026-11-17, REQUIREMENTS.md "Intentional designs"). */
export async function tagLabels(
  names: string[],
  ui: string,
  search?: Promise<SearchOutcome>,
  lookup: (name: string) => Promise<SmartTag | null> = smartTag,
): Promise<Record<string, string>> {
  if (names.length === 0) return {};
  const o = search && (await search);
  const refused = !!o && o.state === "error" && !!o.limited;
  const found = refused
    ? []
    : await Promise.all(names.map((n) => lookup(n).catch(() => null)));
  return Object.fromEntries(
    names.map((n, i) => [n, found[i] ? tagName(found[i], ui) : n]),
  );
}

/** Exchange rates for prices in another currency; none (plain yen) when the rate service fails or stalls. */
export async function exchangeRates(): Promise<Rates> {
  "use cache";
  // refreshed every 12 hours, as master's browser cache was
  cacheLife({ stale: 3600, revalidate: 43200, expire: 86400 });
  const symbols = CURRENCIES.filter((c) => c !== "JPY").join(",");
  const res = await fetch(
    `https://api.frankfurter.dev/v1/latest?base=JPY&symbols=${symbols}`,
    { signal: AbortSignal.timeout(RATES_TIMEOUT_MS) },
  );
  if (!res.ok) throw new Error(`rates: ${res.status}`);
  return (await res.json()).rates as Rates;
}

const CATALOGUES = {
  zh: () => import("@astryxdesign/core/locales/zh-CN.generated.js"),
  ja: () => import("@astryxdesign/core/locales/ja-JP.generated.js"),
  ko: () => import("@astryxdesign/core/locales/ko-KR.generated.js"),
};

/**
 * The component library's own strings (pagination, close buttons) in the interface language; English is built in.
 * The strings the library ships in English only come from ASTRYX_GAPS, under the library's own.
 */
export async function componentCatalogue(
  ui: Settings["ui"],
): Promise<Record<string, string> | undefined> {
  return ui === "en"
    ? undefined
    : { ...ASTRYX_GAPS[ui], ...(await CATALOGUES[ui]()).default };
}
