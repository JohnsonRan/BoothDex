import { expect, test } from "bun:test";
import {
  AppRouterContext,
  type AppRouterInstance,
} from "next/dist/shared/lib/app-router-context.shared-runtime";
import { renderToStaticMarkup } from "react-dom/server";
import { Providers } from "@/components/providers";
import { browserMessages } from "@/lib/dictionaries";
import { DEFAULT_SETTINGS } from "@/lib/settings-core";
import { RowMultiSelector } from "./row-multi-selector";

test("the server draws the features clause in full, so the browser can keep it until its code arrives", () => {
  const html = renderToStaticMarkup(
    <AppRouterContext value={{} as AppRouterInstance}>
      <Providers settings={DEFAULT_SETTINGS} messages={browserMessages("en")}>
        <RowMultiSelector
          text="Quest"
          label="Features"
          isLabelHidden
          placeholder="Features"
          hasClear
          options={[{ value: "quest", label: "Quest" }]}
          value={["quest"]}
          formatValue={() => "Quest"}
          onChange={() => {}}
        />
      </Providers>
    </AppRouterContext>,
  );
  const holder = html.match(
    /<div style="display:contents">([\s\S]*)<\/div>$/,
  )?.[1];
  expect(holder).toContain('role="combobox"');
  expect(holder).toContain(">Quest<");
});
