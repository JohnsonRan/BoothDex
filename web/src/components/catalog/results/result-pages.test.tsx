import { expect, test } from "bun:test";
import {
  AppRouterContext,
  type AppRouterInstance,
} from "next/dist/shared/lib/app-router-context.shared-runtime";
import { renderToStaticMarkup } from "react-dom/server";
import { AccountProvider } from "@/components/account/session";
import { Providers } from "@/components/providers";
import type { Filters } from "@/lib/catalog";
import { DEFAULT_FILTERS } from "@/lib/catalog";
import { browserMessages, MESSAGES, translator } from "@/lib/dictionaries";
import { DEFAULT_SETTINGS } from "@/lib/settings-core";
import { tileOf } from "./item-tile";
import { nextGridEpoch, ResultPages } from "./result-pages";
import { item } from "./results-grid.test";

const tile = tileOf(item, DEFAULT_SETTINGS, {}, translator("en"));

const render = (
  page: number,
  count: number,
  total: number,
  filters: Filters = DEFAULT_FILTERS,
) =>
  renderToStaticMarkup(
    <AppRouterContext value={{ refresh() {} } as unknown as AppRouterInstance}>
      <Providers settings={DEFAULT_SETTINGS} messages={browserMessages("en")}>
        <AccountProvider>
          <div id="probe">
            <ResultPages
              page={page}
              total={total}
              count={count}
              pageSize={24}
              tiles={count ? [tile] : []}
              filters={filters}
              lexical={false}
              settings={DEFAULT_SETTINGS}
              rates={{}}
            />
          </div>
        </AccountProvider>
      </Providers>
    </AppRouterContext>,
  );

test("ResultPages renders nothing when count reaches zero so pagination stops cleanly", () => {
  expect(render(1, 0, 0)).toContain('<div id="probe"></div>');
});

test("ResultPages offers the pull for the page above only when opened past page 1, and no links", () => {
  const pull = (n: number) =>
    MESSAGES.en["list.pullPrev"].replace("{n}", String(n));
  const page1 = render(1, 48, 2);
  expect(page1).not.toContain(pull(0).replace("0", ""));

  const page2 = render(2, 48, 2);
  expect(page2).toContain(pull(1));
  expect(page2).not.toContain('href="/"');

  const page3 = render(3, 72, 3, { ...DEFAULT_FILTERS, view: "for-you" });
  expect(page3).toContain(pull(2));
  expect(page3).not.toContain('href="?v=for-you&amp;page=2"');
  expect(page3).not.toContain('href="?v=for-you"');
});

test("nextGridEpoch remounts on soft navigation outside loaded pages and preserves loaded scroll on refresh", () => {
  expect(nextGridEpoch(0, 2, 3, 3, false)).toBe(1);
  expect(nextGridEpoch(0, 1, 3, 3, false)).toBe(1);
  expect(nextGridEpoch(0, 1, 3, 4, false)).toBe(1);
  expect(nextGridEpoch(0, 1, 5, 8, false)).toBe(1);
  expect(nextGridEpoch(0, 3, 1, 3, false)).toBe(0);
  expect(nextGridEpoch(0, 1, 1, 3, false)).toBe(0);
  expect(nextGridEpoch(0, 3, 1, 1, false)).toBe(1);
  expect(nextGridEpoch(0, 1, 1, 1, true)).toBe(1);
});
