import { expect, test } from "bun:test";
import { VStack } from "@astryxdesign/core/Stack";
import {
  AppRouterContext,
  type AppRouterInstance,
} from "next/dist/shared/lib/app-router-context.shared-runtime";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { AccountProvider } from "@/components/account/session";
import { FilterUrlProvider } from "@/components/catalog/filter/filter-url";
import { KeepResults } from "@/components/catalog/refresh";
import { Providers } from "@/components/providers";
import type { Recognition } from "@/lib/api-types";
import { DEFAULT_FILTERS, type Filters, filtersToQuery } from "@/lib/catalog";
import { browserMessages, MESSAGES, translator } from "@/lib/dictionaries";
import type { SearchOutcome } from "@/lib/server-data";
import { DEFAULT_SETTINGS } from "@/lib/settings-core";
import { ExpansionNote, RelatedSearches, TypoNote } from "./result-notes";
import { ResultPages } from "./result-pages";
import {
  EmptyResults,
  ForYouEmpty,
  PendingNote,
  SemanticNote,
  SignInRequired,
} from "./result-states";
import { ResultCount, Results } from "./results";
import { item } from "./results-grid.test";

const wrap = (filters: Filters, node: ReactNode) =>
  renderToStaticMarkup(
    <AppRouterContext value={{} as AppRouterInstance}>
      <Providers settings={DEFAULT_SETTINGS} messages={browserMessages("en")}>
        <AccountProvider>
          <FilterUrlProvider filters={filters}>{node}</FilterUrlProvider>
        </AccountProvider>
      </Providers>
    </AppRouterContext>,
  );

const results = (
  { wider_counts: wider = [], ...result }: Record<string, unknown>,
  opts: {
    filters?: Filters;
    related?: { label: string; q: string }[];
  } = {},
) =>
  Results({
    related: Promise.resolve(opts.related ?? []),
    outcome: Promise.resolve({
      state: "ok",
      ms: 1,
      serverMs: 1,
      // the API always sends what it read the query as and what it expanded it with
      result: { recognized: [], expanded_with: [], ...result },
      facets: { wider_counts: wider },
    } as unknown as SearchOutcome),
    rates: Promise.resolve({}),
    settings: { ...DEFAULT_SETTINGS, ui: "en" },
    filters: opts.filters ?? { ...DEFAULT_FILTERS, q: "skirt" },
    names: { categories: [], avatars: [], tags: {} },
    noSemantic: false,
  });

const collect = (tree: unknown, type: unknown) => {
  const found: { key: string | null; props: Record<string, unknown> }[] = [];
  const walk = (node: unknown) => {
    if (Array.isArray(node)) return node.forEach(walk);
    if (!node || typeof node !== "object" || !("props" in node)) return;
    const el = node as {
      type: unknown;
      key: string | null;
      props: Record<string, unknown>;
    };
    if (el.type === type) found.push(el);
    walk(el.props.children);
    walk(el.props.related);
  };
  walk(tree);
  return found;
};

test("a model read from a misspelt word is named, and the words as typed are offered, keeping the other filters", () => {
  const filters = { ...DEFAULT_FILTERS, q: "chifon dress", free: true };
  const chiffon: Recognition = {
    kind: "avatar",
    slug: "chiffon",
    words: ["chifon"],
    typo: true,
  };
  const note = (nameTypo: boolean, recognized: Recognition[] = []) =>
    wrap(
      filters,
      <TypoNote
        result={{ name_typo: nameTypo, recognized }}
        avatars={[["chiffon", "Chiffon"]]}
        filters={filters}
        t={translator("en")}
      />,
    );
  const named = note(true, [chiffon]);
  expect(named).toContain(
    'href="?q=chifon+dress&amp;typo=false&amp;free=true"',
  );
  expect(named).toContain("Search instead for &quot;chifon dress&quot;");
  expect(named).toContain(
    "No item has the word &quot;chifon&quot;, so it was read as the avatar Chiffon.",
  );
  expect(named).not.toContain("matched nothing as typed");
  const { typo: _, ...before } = chiffon;
  expect(note(true, [before as Recognition])).toContain(
    "matched nothing as typed",
  );
  expect(note(false)).toContain("matched nothing as typed");
  expect(note(false)).not.toContain("<a ");
});

test("a search that also matched its translations names them and offers the words alone, keeping the other choices", () => {
  const filters = { ...DEFAULT_FILTERS, q: "tail", free: true };
  const note = (f: Filters) =>
    wrap(f, <ExpansionNote words={["尻尾", "しっぽ"]} t={translator("en")} />);
  expect(note(filters)).toContain(
    "Also showing matches for &quot;尻尾 · しっぽ&quot;",
  );
  expect(note(filters)).toContain(
    'href="?q=tail&amp;expand=false&amp;free=true"',
  );
  expect(note({ ...filters, noTypo: true })).toContain(
    'href="?q=tail&amp;typo=false&amp;expand=false&amp;free=true"',
  );
});

test("the results carry the translation note and related searches only when present", async () => {
  const base = {
    items: [item],
    total: 1,
    page: 1,
    total_pages: 1,
    per_page: 30,
  };
  expect(
    collect(
      await results({ ...base, expanded_with: ["スカート"] }),
      ExpansionNote,
    ).map((e) => e.props.words),
  ).toEqual([["スカート"]]);
  expect(
    collect(await results({ ...base, expanded_with: [] }), ExpansionNote),
  ).toEqual([]);
  expect(collect(await results(base), ExpansionNote)).toEqual([]);

  const searches = [{ label: "long skirt", q: "long skirt" }];
  expect(
    collect(await results(base, { related: searches }), RelatedSearches).map(
      (e) => e.props.searches,
    ),
  ).toEqual([searches]);
  expect(
    collect(await results(base, { related: [] }), RelatedSearches),
  ).toEqual([]);
});

test("a related search replaces the words, keeps the filters and the model names the API kept, and searches anew", () => {
  const filters = {
    ...DEFAULT_FILTERS,
    q: "Shinano skirt",
    free: true,
    noTypo: true,
    noExpand: true,
  };
  const html = wrap(
    filters,
    <RelatedSearches
      searches={[
        { label: "long skirt", q: "Shinano long skirt" },
        { label: "ミニスカート", q: "Shinano ミニスカート" },
      ]}
      t={translator("en")}
    />,
  );
  expect(html).toContain("Related searches");
  expect(html).toContain('href="?q=Shinano+long+skirt&amp;free=true"');
  expect(html).toContain(
    `href="?q=Shinano+${encodeURIComponent("ミニスカート")}&amp;free=true"`,
  );
  expect(html.match(/<a /g)?.length).toBe(2);
});

test("an empty search offers typo escape and related searches inside the empty state", async () => {
  const typoFilters = { ...DEFAULT_FILTERS, q: "chifon dress", free: true };
  const typoPage = async (nameTypo: boolean) =>
    wrap(
      typoFilters,
      await results(
        { items: [], total: 0, name_typo: nameTypo, typo_tolerant: nameTypo },
        { filters: typoFilters },
      ),
    );
  expect(await typoPage(true)).toContain(
    'href="?q=chifon+dress&amp;typo=false',
  );
  expect(await typoPage(false)).not.toContain("typo=false");

  const filters = { ...DEFAULT_FILTERS, q: "skirt", free: true };
  const emptyPage = async (searches: { label: string; q: string }[]) =>
    wrap(
      filters,
      await results(
        { items: [], total: 0, semantic: "used" },
        { filters, related: searches },
      ),
    );
  const html = await emptyPage([{ label: "long skirt", q: "long skirt" }]);
  const title = html.indexOf("No items found");
  expect(title).toBeGreaterThan(-1);
  expect(html.indexOf("Related searches")).toBeGreaterThan(title);
  expect(html).toContain('href="?q=long+skirt&amp;free=true"');
  expect(await emptyPage([])).not.toContain("Related searches");
});

test("Results passes the full 24-item batch to ResultPages, and stricter-limit refusal offers the check", async () => {
  const items = Array.from({ length: 24 }, (_, i) => ({ ...item, id: i + 1 }));
  const base = { items, total: 48, page: 2, total_pages: 2, per_page: 24 };
  const rendered = collect(
    await results(base, { filters: DEFAULT_FILTERS }),
    ResultPages,
  )[0]?.props;
  expect(rendered?.tiles).toHaveLength(24);
  expect(rendered?.page).toBe(2);
  expect(rendered?.pageSize).toBe(24);

  const offer = { siteKey: "0x-site" };
  const shown = (await Results({
    related: Promise.resolve([]),
    outcome: Promise.resolve({ state: "error", offer }),
    rates: Promise.resolve({}),
    settings: DEFAULT_SETTINGS,
    filters: DEFAULT_FILTERS,
    names: { categories: [], avatars: [], tags: {} },
    noSemantic: false,
  })) as { type: unknown; props: Record<string, unknown> };
  expect(shown.type).toBe(KeepResults);
  expect(shown.props).toEqual({ failure: "error", offer });
});

test("pending and unavailable semantic notes render both with results and when empty", async () => {
  const filters = { ...DEFAULT_FILTERS, q: "silky strands" };
  const tree = (semantic: string, count: number) =>
    results(
      {
        items: count ? [item] : [],
        total: count,
        semantic,
        page: 1,
        total_pages: 1,
        per_page: 20,
      },
      { filters },
    );
  for (const count of [0, 3]) {
    const pending = collect(await tree("pending", count), PendingNote);
    expect(pending).toHaveLength(1);
    expect(pending[0]?.key).toBe(filtersToQuery(filters));
    expect(pending[0]?.props).toEqual({
      pending: MESSAGES.en["list.semanticPending"],
      unavailable: MESSAGES.en["list.semanticUnavailable"],
    });
    expect(collect(await tree("unavailable", count), PendingNote)).toHaveLength(
      0,
    );
    expect(collect(await tree("used", count), PendingNote)).toHaveLength(0);

    const unavailable = collect(await tree("unavailable", count), SemanticNote);
    expect(unavailable).toHaveLength(1);
    expect(unavailable[0]?.props).toEqual({
      text: MESSAGES.en["list.semanticUnavailable"],
    });
    expect(collect(await tree("used", count), SemanticNote)).toHaveLength(0);
  }
});

test("signed-out favourites render a sign-in prompt and omit the count", async () => {
  const filters = { ...DEFAULT_FILTERS, view: "favourites" as const };
  const body = (await Results({
    related: Promise.resolve([]),
    outcome: Promise.resolve({ state: "unauthorized" }),
    rates: Promise.resolve({}),
    settings: { ...DEFAULT_SETTINGS, ui: "en" },
    filters,
    names: { categories: [], avatars: [], tags: {} },
    noSemantic: false,
  })) as { type: unknown };
  expect(body.type).toBe(SignInRequired);
  const html = wrap(filters, body as ReactNode);
  expect(html).toContain(MESSAGES.en["fav.signInTitle"]);
  expect(html).toContain(MESSAGES.en["account.signIn"]);

  expect(
    await ResultCount({
      outcome: Promise.resolve({ state: "unauthorized" }),
      settings: { ...DEFAULT_SETTINGS, ui: "en" },
      hasQuery: false,
    }),
  ).toBeNull();
});

test("signed-out and cold-start For you views render their own states, while filtered-empty keeps wider suggestions", async () => {
  const filters = { ...DEFAULT_FILTERS, view: "for-you" as const };
  const unauth = (await Results({
    related: Promise.resolve([]),
    outcome: Promise.resolve({ state: "unauthorized" }),
    rates: Promise.resolve({}),
    settings: { ...DEFAULT_SETTINGS, ui: "en" },
    filters,
    names: { categories: [], avatars: [], tags: {} },
    noSemantic: false,
  })) as { type: unknown };
  expect(unauth.type).toBe(SignInRequired);
  expect(wrap(filters, unauth as ReactNode)).toContain(
    MESSAGES.en["forYou.signInTitle"],
  );
  expect(
    await ResultCount({
      outcome: Promise.resolve({ state: "unauthorized" }),
      settings: { ...DEFAULT_SETTINGS, ui: "en" },
      hasQuery: false,
    }),
  ).toBeNull();

  const coldTree = await results(
    { items: [], total: 0, recommendation: "empty" },
    { filters },
  );
  expect(collect(coldTree, ForYouEmpty)).toHaveLength(1);
  expect(collect(coldTree, EmptyResults)).toHaveLength(0);
  const coldHtml = wrap(filters, coldTree);
  expect(coldHtml).toContain(MESSAGES.en["forYou.empty"]);
  expect(coldHtml).toContain(MESSAGES.en["forYou.emptyDesc"]);
  expect(coldHtml).toContain(MESSAGES.en["title.backToAll"]);

  const filtered = { ...filters, free: true };
  const filteredTree = await results(
    { items: [], total: 0, recommendation: "hybrid", wider_counts: [5] },
    { filters: filtered },
  );
  expect(collect(filteredTree, ForYouEmpty)).toHaveLength(0);
  expect(collect(filteredTree, EmptyResults)).toHaveLength(1);
  // the facets' counts without each clause become the wider searches offered
  expect(collect(filteredTree, EmptyResults)[0].props.wider).toEqual([
    { key: "price", label: "Price is Free", count: 5 },
  ]);
  expect(wrap(filtered, filteredTree)).toContain(MESSAGES.en["list.empty"]);
});

test("the fit marks are hidden while an avatar is picked or typed", async () => {
  const base = {
    items: [item],
    total: 1,
    page: 1,
    total_pages: 1,
    per_page: 30,
  };
  const hidden = async (result: Record<string, unknown>, filters: Filters) =>
    collect(await results(result, { filters }), VStack).some(
      (e) => e.props["data-avatar-picked"] !== undefined,
    );
  expect(await hidden(base, { ...DEFAULT_FILTERS, q: "skirt" })).toBe(false);
  expect(await hidden(base, { ...DEFAULT_FILTERS, avatar: "shinano" })).toBe(
    true,
  );
  const typed: Recognition = {
    kind: "avatar",
    slug: "shinano",
    words: ["shinano"],
    typo: false,
  };
  expect(
    await hidden(
      { ...base, recognized: [typed] },
      { ...DEFAULT_FILTERS, q: "shinano" },
    ),
  ).toBe(true);
});
