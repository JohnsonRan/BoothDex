import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import en from "@astryxdesign/core/locales/en.json";
import { astryxImports } from "../../tools/astryx-imports.mjs";
import { extractAstryxKeys } from "../../tools/astryx-keys.mjs";
import ASTRYX_KEYS from "./astryx-keys.json";
import { ASTRYX_WORDING } from "./astryx-wording";

test("extractAstryxKeys keeps ternary branches and calls while skipping catalogue object keys", () => {
  const input =
    '({"@astryx.a":"A","@astryx.b":"B"}); t(x?"@astryx.a":"@astryx.c"); t("@astryx.d")';
  expect([...extractAstryxKeys(input)].sort()).toEqual([
    "@astryx.a",
    "@astryx.c",
    "@astryx.d",
  ]);
});

test("the key list was read from a build of the installed Astryx and the site's current imports", () => {
  // when this fails: bunx next build && bun run astryx-keys
  const core = JSON.parse(
    readFileSync(
      join(
        import.meta.dir,
        "../../node_modules/@astryxdesign/core/package.json",
      ),
      "utf8",
    ),
  );
  expect(core.version).toBe(ASTRYX_KEYS.astryx);
  expect(astryxImports(join(import.meta.dir, ".."))).toEqual(
    ASTRYX_KEYS.imports,
  );
});

test("every listed key is a library key, and every site override is listed", () => {
  for (const key of ASTRYX_KEYS.keys) expect(en, key).toHaveProperty([key]);
  for (const [ui, messages] of Object.entries(ASTRYX_WORDING))
    for (const key of Object.keys(messages))
      expect(ASTRYX_KEYS.keys, `${ui} ${key}`).toContain(key);
});
