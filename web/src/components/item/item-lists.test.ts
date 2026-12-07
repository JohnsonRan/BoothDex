import { expect, test } from "bun:test";
import type { LinkedAvatar } from "@/lib/api-types";
import { orderFitAvatars } from "./item-lists";

const linked = ["a", "b", "c", "d", "e"].map(
  (slug): LinkedAvatar => ({
    slug,
    en: slug,
    ja: null,
    ko: null,
    image_url: null,
  }),
);
const own = (...slugs: string[]) => slugs.map((slug) => ({ slug, en: slug }));
const order = (picked: string[], owned: string[]) => {
  const r = orderFitAvatars(linked, picked, own(...owned));
  return { slugs: r.avatars.map((a) => a.slug), active: [...r.active] };
};

test("picked avatars lead in the picked order, then the owned in the order registered, then the rest", () => {
  expect(order(["d", "b"], ["e", "b", "a"])).toEqual({
    slugs: ["d", "b", "e", "a", "c"],
    active: ["d", "b", "e", "a"],
  });
});

test("an avatar both picked and owned appears once; slugs the item does not fit are ignored", () => {
  expect(order(["c", "x"], ["c", "y"])).toEqual({
    slugs: ["c", "a", "b", "d", "e"],
    active: ["c"],
  });
});

test("with no match the list stays as it was", () => {
  expect(order([], []).slugs).toEqual(["a", "b", "c", "d", "e"]);
  expect(order(["x"], ["y"])).toEqual({
    slugs: ["a", "b", "c", "d", "e"],
    active: [],
  });
});

test("a match past the fold is pinned before it", () => {
  const many = Array.from(
    { length: 20 },
    (_, i): LinkedAvatar => ({
      slug: `s${i}`,
      en: `s${i}`,
      ja: null,
      ko: null,
      image_url: null,
    }),
  );
  const r = orderFitAvatars(many, [], own("s17"));
  expect(r.avatars.slice(0, 12).map((a) => a.slug)).toContain("s17");
  expect(r.avatars[0].slug).toBe("s17");
});
