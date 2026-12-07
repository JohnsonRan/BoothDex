import { expect, test } from "bun:test";
import type { ItemResponse, LinkedAvatar } from "@/lib/api-types";
import type { Avatar } from "@/lib/catalog";
import { resolveAvatarFit } from "./item-actions";

const linked = (
  slug: string,
  image_url: string | null = null,
): LinkedAvatar => ({
  slug,
  en: slug,
  ja: null,
  ko: null,
  image_url,
});
const item = (slugs: string[], avatar_slug: string | null = null) =>
  ({
    linked_avatars: slugs.map((s) => linked(s, `${s}.png`)),
    avatar_slug,
  }) as ItemResponse;
const own = (slug: string, image_url?: string): Avatar => ({
  slug,
  en: slug,
  image_url,
});

test("picked avatars: the first picked fit leads, the others count as +N", () => {
  const i = item(["kipfel", "manuka", "shinano"]);
  const r = resolveAvatarFit(i, ["shinano", "kipfel", "rusk"], []);
  expect(r).toMatchObject({ kind: "fit", extra: 1 });
  expect(r?.kind === "fit" && r.avatar.slug).toBe("shinano");
  expect(resolveAvatarFit(i, ["manuka"], [])).toMatchObject({
    kind: "fit",
    extra: 0,
  });
  expect(resolveAvatarFit(i, ["shinano", "shinano"], [])).toMatchObject({
    kind: "fit",
    extra: 0,
  });
});

test("one picked avatar not fitted: an owned one is known, another is looked up", () => {
  const i = item(["kipfel"]);
  expect(resolveAvatarFit(i, ["manuka"], [own("manuka")])).toEqual({
    kind: "miss",
    avatar: own("manuka"),
  });
  expect(resolveAvatarFit(i, ["manuka"], [own("shinano")])).toEqual({
    kind: "lookup",
    slug: "manuka",
  });
});

test("several picked avatars, none fitted: nothing is said", () => {
  expect(resolveAvatarFit(item(["kipfel"]), ["a", "b"], [own("a")])).toBeNull();
});

test("none picked: the owned avatars the item fits, in the order registered, with the item's picture first", () => {
  const i = item(["kipfel", "manuka", "shinano"]);
  const r = resolveAvatarFit(
    i,
    [],
    [own("shinano"), own("rusk"), own("kipfel")],
  );
  expect(r).toEqual({
    kind: "fit",
    avatar: linked("shinano", "shinano.png"),
    extra: 1,
  });
  const keep = resolveAvatarFit(
    { ...i, linked_avatars: [linked("kipfel")] },
    [],
    [own("kipfel", "own.png")],
  );
  expect(keep?.kind === "fit" && keep.avatar.image_url).toBe("own.png");
});

test("none picked: one owned avatar the item does not fit is named, several are not", () => {
  const i = item(["kipfel"]);
  expect(resolveAvatarFit(i, [], [own("manuka")])).toEqual({
    kind: "miss",
    avatar: own("manuka"),
  });
  expect(resolveAvatarFit(i, [], [own("manuka"), own("rusk")])).toBeNull();
});

test("none picked: universal items, avatar bodies and no owned avatars say nothing", () => {
  expect(resolveAvatarFit(item([]), [], [own("manuka")])).toBeNull();
  expect(
    resolveAvatarFit(item(["manuka"], "manuka"), [], [own("manuka")]),
  ).toBeNull();
  expect(resolveAvatarFit(item(["manuka"]), [], [])).toBeNull();
});
