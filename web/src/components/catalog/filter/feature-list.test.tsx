import { expect, test } from "bun:test";
import {
  AppRouterContext,
  type AppRouterInstance,
} from "next/dist/shared/lib/app-router-context.shared-runtime";
import { renderToStaticMarkup } from "react-dom/server";
import { Providers } from "@/components/providers";
import { browserMessages } from "@/lib/dictionaries";
import { DEFAULT_SETTINGS } from "@/lib/settings-core";
import { FeatureList } from "./feature-list";

const render = (counts: Record<string, number> | null) =>
  renderToStaticMarkup(
    <AppRouterContext value={{} as AppRouterInstance}>
      <Providers settings={DEFAULT_SETTINGS} messages={browserMessages("en")}>
        <FeatureList value={["ma"]} counts={counts} onChange={() => {}} />
      </Providers>
    </AppRouterContext>,
  );

// whether each checkbox is checked, in the list's order (Quest, MA, lilToon, Poiyomi, VRCFury)
const checked = (html: string) =>
  [...html.matchAll(/<input [^>]*type="checkbox"[^>]*>/g)].map((m) =>
    m[0].includes("checked"),
  );

test("the feature list checks the URL's features and shows each feature's count once the search answers", () => {
  const html = render({ quest: 1234, ma: 56 });
  expect(checked(html)).toEqual([false, true, false, false, false]);
  expect(html).toContain(">1,234<");
  expect(html).toContain(">56<");
  // a feature the search did not count reads zero
  expect(html).toContain(">0<");
});

test("the feature list shows no count before the search answers", () => {
  const html = render(null);
  expect(html).not.toContain(">0<");
  expect(html).not.toContain(">56<");
});
