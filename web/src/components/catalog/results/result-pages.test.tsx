import { expect, test } from "bun:test";
import {
  AppRouterContext,
  type AppRouterInstance,
} from "next/dist/shared/lib/app-router-context.shared-runtime";
import { renderToStaticMarkup } from "react-dom/server";
import { Providers } from "@/components/providers";
import { DEFAULT_FILTERS } from "@/lib/catalog";
import { browserMessages } from "@/lib/dictionaries";
import { DEFAULT_SETTINGS } from "@/lib/settings-core";
import { ResultPages } from "./result-pages";

test("ResultPages renders nothing when count reaches zero so pagination stops cleanly", () => {
  const html = renderToStaticMarkup(
    <AppRouterContext value={{ refresh() {} } as unknown as AppRouterInstance}>
      <Providers
        settings={DEFAULT_SETTINGS}
        messages={browserMessages(DEFAULT_SETTINGS.ui)}
      >
        <div id="probe">
          <ResultPages
            page={1}
            total={0}
            count={0}
            pageSize={100}
            tiles={[]}
            partial={false}
            filters={{ ...DEFAULT_FILTERS, view: "for-you" }}
            lexical={false}
            settings={DEFAULT_SETTINGS}
            rates={{}}
          />
        </div>
      </Providers>
    </AppRouterContext>,
  );
  expect(html).toContain('<div id="probe"></div>');
});
