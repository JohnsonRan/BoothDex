// Writes src/lib/astryx-keys.json: the Astryx message keys the site's client code can look up, read from a
// `next build`, and the Astryx version and imports that build was made from. componentCatalogue (lib/server-data.ts) sends only
// these keys to the browser; the full catalogue is 708 keys, mostly for components the site does not use.
// Astryx names every message by a literal id, so a key the bundles never mention is never looked up.
// astryx-keys.test.ts fails when the installed Astryx or the site's imports differ from the ones recorded here.
//   bunx next build && bun run astryx-keys
import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { astryxImports } from "./astryx-imports.mjs";

/**
 * Collects Astryx message keys used as values (calls, ternaries) while skipping object-property keys in fallback
 * catalogue literals (`{"@astryx.x":"..."}`).
 * @param {string} code
 * @param {Set<string>} [out]
 * @returns {Set<string>}
 */
export function extractAstryxKeys(code, out = new Set()) {
  for (const m of code.matchAll(/["'`](@astryx\.[A-Za-z0-9_.]+?)["'`]/g)) {
    let i = m.index - 1;
    while (i >= 0 && /\s/.test(code[i])) i--;
    let j = m.index + m[0].length;
    while (j < code.length && /\s/.test(code[j])) j++;
    if ((code[i] === "{" || code[i] === ",") && code[j] === ":") continue;
    out.add(m[1]);
  }
  return out;
}

if (import.meta.main) {
  const web = join(import.meta.dirname, "..");
  const keys = new Set();
  /** @param {string} dir */
  const walk = (dir) => {
    for (const name of readdirSync(dir)) {
      const path = join(dir, name);
      if (statSync(path).isDirectory()) walk(path);
      else if (path.endsWith(".js"))
        extractAstryxKeys(readFileSync(path, "utf8"), keys);
    }
  };
  walk(join(web, ".next/static/chunks"));
  const known = Object.keys(
    JSON.parse(
      readFileSync(
        join(web, "node_modules/@astryxdesign/core/locales/en.json"),
        "utf8",
      ),
    ),
  );
  const { version } = JSON.parse(
    readFileSync(
      join(web, "node_modules/@astryxdesign/core/package.json"),
      "utf8",
    ),
  );
  const used = known.filter((k) => keys.has(k)).sort();
  if (!used.length)
    throw new Error(
      "no Astryx keys in .next/static: run `bunx next build` first",
    );
  writeFileSync(
    join(web, "src/lib/astryx-keys.json"),
    `${JSON.stringify({ astryx: version, imports: astryxImports(join(web, "src")), keys: used }, null, 2)}\n`,
  );
  console.log(`astryx-keys: ${used.length} of ${known.length} keys`);
}
