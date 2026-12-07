import { expect, test } from "bun:test";
import { translator } from "@/lib/dictionaries";
import { avatarChoices } from "./avatar-choices";
import { visibleRailHeader } from "./filter-rail";

test("visibleRailHeader shrinks from the full header height to zero as the page scrolls past it", () => {
  expect(visibleRailHeader(56, 0)).toBe(56);
  expect(visibleRailHeader(56, 20)).toBe(36);
  expect(visibleRailHeader(56, 56)).toBe(0);
  expect(visibleRailHeader(56, 200)).toBe(0);
});

test("visibleRailHeader clamps negative overscroll and empty headers", () => {
  expect(visibleRailHeader(64, -18)).toBe(64);
  expect(visibleRailHeader(0, 0)).toBe(0);
});

test("avatarChoices offers the owned avatars, and another list of several, as one option each", () => {
  const t = translator("en");
  const owned = [
    { slug: "shinano", en: "Shinano" },
    { slug: "kipfel", en: "Kipfel" },
  ];
  const all: [string, string][] = [["manuka", "Manuka"]];
  const labels = (a: string, o = owned) =>
    avatarChoices(a, o, all, t).options.map((c) =>
      "label" in c ? `${c.value}=${c.label}` : "-",
    );
  // the owned pair in either order is the "mine" option
  expect(labels("")).toEqual([
    "shinano+kipfel=My avatars",
    "-",
    "manuka=Manuka",
  ]);
  expect(avatarChoices("kipfel+shinano", owned, all, t).value).toBe(
    "shinano+kipfel",
  );
  // a list from a link that is not the owned set gets its own option
  expect(labels("manuka+kipfel")).toEqual([
    "shinano+kipfel=My avatars",
    "manuka+kipfel=2 avatars",
    "-",
    "manuka=Manuka",
  ]);
  expect(avatarChoices("manuka+kipfel", owned, all, t).value).toBe(
    "manuka+kipfel",
  );
  // nothing owned and one avatar: the plain list
  expect(labels("manuka", [])).toEqual(["manuka=Manuka"]);
  // one owned avatar is its own option, with no second option of the same value
  const one = [{ slug: "manuka", en: "Manuka" }];
  expect(labels("manuka", one)).toEqual(["manuka=Manuka"]);
  expect(avatarChoices("manuka", one, all, t).value).toBe("manuka");
});
