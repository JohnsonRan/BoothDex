import { expect, test } from "bun:test";
import en from "@astryxdesign/core/locales/en.json";
import ja from "@astryxdesign/core/locales/ja-JP.json";
import ko from "@astryxdesign/core/locales/ko-KR.json";
import zh from "@astryxdesign/core/locales/zh-CN.json";
import { ASTRYX_WORDING } from "./astryx-wording";

type Catalogue = Record<string, { defaultMessage: string }>;
const UPSTREAM: Record<keyof typeof ASTRYX_WORDING, Catalogue> = { zh, ja, ko };
const source = en as Catalogue;
// the argument names a message takes, plural and number arguments included
const args = (m: string) => [
  ...new Set([...m.matchAll(/\{\s*(\w+)\s*[,}]/g)].map((x) => x[1]).sort()),
];

test("each override is a library key, takes the same arguments and changes the library's wording", () => {
  for (const [ui, messages] of Object.entries(ASTRYX_WORDING)) {
    const upstream = UPSTREAM[ui as keyof typeof ASTRYX_WORDING];
    for (const [key, message] of Object.entries(messages)) {
      expect(source[key], key).toBeDefined();
      expect(args(message), `${ui} ${key}`).toEqual(
        args(source[key].defaultMessage),
      );
      expect(upstream[key]?.defaultMessage, `${ui} ${key}`).not.toBe(message);
    }
  }
});
