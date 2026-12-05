import { expect, test } from "bun:test";
import {
  AppRouterContext,
  type AppRouterInstance,
} from "next/dist/shared/lib/app-router-context.shared-runtime";
import { renderToStaticMarkup } from "react-dom/server";
import { AccountProvider } from "@/components/account/session";
import { Providers } from "@/components/providers";
import { browserMessages } from "@/lib/dictionaries";
import { DEFAULT_SETTINGS } from "@/lib/settings-core";
import { SettingsPanelBody } from "./panels";

test("About downloads the API specification the API serves", () => {
  const html = renderToStaticMarkup(
    <AppRouterContext value={{} as AppRouterInstance}>
      <Providers settings={DEFAULT_SETTINGS} messages={browserMessages("en")}>
        <AccountProvider>
          <SettingsPanelBody panel="about" />
        </AccountProvider>
      </Providers>
    </AppRouterContext>,
  );
  const link = html.match(/<a [^>]*href="\/api\/v1\/openapi.yaml"[^>]*>/)?.[0];
  expect(link).toContain('download="boothdex-openapi.yaml"');
  expect(link).toContain('aria-label="Download API specification"');
});
