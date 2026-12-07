import { expect, test } from "bun:test";
import {
  AppRouterContext,
  type AppRouterInstance,
} from "next/dist/shared/lib/app-router-context.shared-runtime";
import { renderToStaticMarkup } from "react-dom/server";
import { FilterUrlProvider } from "@/components/catalog/filter/filter-url";
import { Providers } from "@/components/providers";
import type { ItemResponse, LinkedAvatar } from "@/lib/api-types";
import { DEFAULT_FILTERS } from "@/lib/catalog";
import { browserMessages, MESSAGES } from "@/lib/dictionaries";
import { DEFAULT_SETTINGS } from "@/lib/settings-core";
import { ItemHost } from "./item-host";
import { FitsAvatars, orderFitAvatars } from "./item-lists";

const avatar = (slug: string): LinkedAvatar => ({
  slug,
  en: slug,
  ja: null,
  ko: null,
  image_url: null,
});
const linked = ["a", "b", "c", "d", "e"].map(avatar);
const own = (...slugs: string[]) => slugs.map((slug) => ({ slug, en: slug }));
const order = (picked: string[], owned: string[]) => {
  const r = orderFitAvatars(linked, picked, own(...owned));
  return {
    slugs: r.avatars.map((a) => a.slug),
    picked: [...r.picked],
    owned: [...r.owned],
  };
};

test("picked avatars lead in the picked order, then the owned in the order registered, then the rest", () => {
  expect(order(["d", "b"], ["e", "b", "a"])).toEqual({
    slugs: ["d", "b", "e", "a", "c"],
    picked: ["d", "b"],
    owned: ["e", "b", "a"],
  });
});

test("an avatar both picked and owned appears once; slugs the item does not fit are ignored", () => {
  expect(order(["c", "x"], ["c", "y"])).toEqual({
    slugs: ["c", "a", "b", "d", "e"],
    picked: ["c"],
    owned: ["c"],
  });
});

test("with no match the list stays as it was", () => {
  expect(order([], []).slugs).toEqual(["a", "b", "c", "d", "e"]);
  expect(order(["x"], ["y"])).toEqual({
    slugs: ["a", "b", "c", "d", "e"],
    picked: [],
    owned: [],
  });
});

test("a match past the fold is pinned before it", () => {
  const many = Array.from({ length: 20 }, (_, i) => avatar(`s${i}`));
  const r = orderFitAvatars(many, [], own("s17"));
  expect(r.avatars.slice(0, 12).map((a) => a.slug)).toContain("s17");
  expect(r.avatars[0].slug).toBe("s17");
  expect([...r.owned]).toEqual(["s17"]);
  expect([...r.picked]).toEqual([]);
});

const renderChips = (
  avatars: LinkedAvatar[],
  pickedFilter: string,
  owned: { slug: string; en: string }[],
) =>
  renderToStaticMarkup(
    <AppRouterContext value={{} as AppRouterInstance}>
      <Providers settings={DEFAULT_SETTINGS} messages={browserMessages("en")}>
        <FilterUrlProvider
          filters={{ ...DEFAULT_FILTERS, avatar: pickedFilter }}
        >
          <ItemHost rates={Promise.resolve({})}>
            <FitsAvatars
              item={{ linked_avatars: avatars } as ItemResponse}
              owned={owned}
            />
          </ItemHost>
        </FilterUrlProvider>
      </Providers>
    </AppRouterContext>,
  );

const chipBlock = (html: string, label: string) => {
  const block = html
    .split('<span data-astryx-pressable=""')
    .slice(1)
    .find((part) => part.includes(`>${label}<`));
  expect(block).toBeDefined();
  return block as string;
};

test("FitsAvatars chips pair green styling with non-color icons and aria-describedby descriptions", () => {
  const avatars = ["plain", "ownedOnly", "pickedOnly", "both"].map(avatar);
  const html = renderChips(
    avatars,
    "pickedOnly+both",
    own("ownedOnly", "both"),
  );

  const ownedId = html.match(
    new RegExp(`<span id="([^"]+)"[^>]*>${MESSAGES.en["detail.ownedAvatar"]}<`),
  )?.[1];
  const pickedId = html.match(
    new RegExp(
      `<span id="([^"]+)"[^>]*>${MESSAGES.en["detail.activeAvatar"]}<`,
    ),
  )?.[1];
  expect(ownedId).toBeDefined();
  expect(pickedId).toBeDefined();

  const ownedChip = chipBlock(html, "ownedOnly");
  expect(ownedChip).toContain('data-color="green"');
  expect(ownedChip).toContain("lucide-user-check");
  expect(ownedChip).not.toContain("lucide-check");
  expect(ownedChip).toMatch(
    new RegExp(`<button[^>]*aria-describedby="${ownedId}"`),
  );

  const pickedChip = chipBlock(html, "pickedOnly");
  expect(pickedChip).toContain('data-color="green"');
  expect(pickedChip).toContain("lucide-check");
  expect(pickedChip).not.toContain("lucide-user-check");
  expect(pickedChip).toMatch(
    new RegExp(`<button[^>]*aria-describedby="${pickedId}"`),
  );

  const bothChip = chipBlock(html, "both");
  expect(bothChip).toContain('data-color="green"');
  expect(bothChip).toContain("lucide-user-check");
  expect(bothChip).toContain("lucide-check");
  expect(bothChip).toMatch(
    new RegExp(`<button[^>]*aria-describedby="${ownedId} ${pickedId}"`),
  );

  const plainChip = chipBlock(html, "plain");
  expect(plainChip).toContain('data-color="default"');
  expect(plainChip).not.toContain("<svg");
  expect(plainChip).not.toContain("aria-describedby");
});

test("FitsAvatars omits hidden descriptions when no chip is picked or owned", () => {
  const html = renderChips([avatar("plain")], "other", own("unrelated"));
  expect(html).not.toContain(MESSAGES.en["detail.ownedAvatar"]);
  expect(html).not.toContain(MESSAGES.en["detail.activeAvatar"]);
});
