import { expect, test } from "bun:test";
import { ownedFilter, picksOwned } from "./owned-avatars";

const owned = [
  { slug: "shinano", en: "Shinano" },
  { slug: "kipfel", en: "Kipfel" },
];

test("picksOwned matches the owned avatars in any order and nothing else", () => {
  expect(ownedFilter(owned)).toBe("shinano+kipfel");
  expect(picksOwned("kipfel+shinano", owned)).toBe(true);
  expect(picksOwned("shinano", owned)).toBe(false);
  expect(picksOwned("shinano+kipfel+manuka", owned)).toBe(false);
  expect(picksOwned("", [])).toBe(false);
});
