import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import {
  ownedFilter,
  picksOwned,
  useOwnedAvatars,
  useOwnedAvatarsRead,
} from "./owned-avatars";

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
  // one owned avatar is picked by its own card
  expect(picksOwned("shinano", owned.slice(0, 1))).toBe(false);
});

/** What the server render reads of the owned avatars. */
function Probe() {
  return `${useOwnedAvatarsRead() === undefined}:${useOwnedAvatars().length}`;
}

test("the server render has read no owned avatars, and shows none", () => {
  expect(renderToStaticMarkup(<Probe />)).toBe("true:0");
});
