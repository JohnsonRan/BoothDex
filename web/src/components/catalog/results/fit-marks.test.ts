import { expect, test } from "bun:test";
import { translator } from "@/lib/dictionaries";
import { markFit } from "./fit-marks";

const tile = (fits: string) => {
  const attrs = new Map<string, string>();
  return {
    dataset: { fits } as DOMStringMap,
    getAttribute: (k: string) => attrs.get(k) ?? null,
    setAttribute: (k: string, v: string) => void attrs.set(k, v),
    removeAttribute: (k: string) => void attrs.delete(k),
  };
};

const shinano = { slug: "shinano", en: "Shinano" };
const kipfel = { slug: "kipfel", en: "Kipfel" };
const manuka = { slug: "manuka", en: "Manuka" };

test("a fit mark draws how many owned avatars fit and labels every one, and follows a change the count hides", () => {
  const el = tile("shinano kipfel manuka");
  markFit(el, [shinano, kipfel], "en", translator("en"));
  expect(el.dataset.fit).toBe("2");
  expect(el.getAttribute("aria-label")).toContain("Shinano, Kipfel");
  // the second fit changes, the drawn count does not
  markFit(el, [shinano, manuka], "en", translator("en"));
  expect(el.getAttribute("aria-label")).toContain("Shinano, Manuka");
  // another interface language with the same names
  markFit(el, [shinano, manuka], "en", translator("ja"));
  expect(el.getAttribute("aria-label")).toBe(
    translator("ja")("tile.fits", { name: "Shinano, Manuka" }),
  );
  // one fit: the icon alone, still named
  markFit(el, [kipfel], "en", translator("en"));
  expect(el.dataset.fit).toBe("");
  expect(el.getAttribute("aria-label")).toContain("Kipfel");
  markFit(el, [], "en", translator("en"));
  expect(el.dataset.fit).toBeUndefined();
  expect(el.getAttribute("aria-label")).toBeNull();
});
