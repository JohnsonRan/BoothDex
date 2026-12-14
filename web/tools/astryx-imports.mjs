// The site's runtime imports from @astryxdesign/core, as "Module#name" ("Module#*" for a namespace or dynamic
// import), sorted. The bundler keeps or drops Astryx code by these, so they decide which message keys the build
// holds (tools/astryx-keys.mjs). Type-only imports and the server's locale catalogues are left out.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

/** @param {string} src the site's source directory */
export function astryxImports(src) {
  const found = new Set();
  const walk = (dir) => {
    for (const name of readdirSync(dir)) {
      const path = join(dir, name);
      if (statSync(path).isDirectory()) walk(path);
      else if (/\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name))
        read(readFileSync(path, "utf8"));
    }
  };
  const read = (text) => {
    for (const m of text.matchAll(
      /import\s+(type\s+)?([^;"]*?)\s*from\s*"@astryxdesign\/core\/([^"]+)"/g,
    )) {
      const [, typeOnly, clause, module] = m;
      if (typeOnly || module.startsWith("locales/")) continue;
      const named = clause.match(/\{([^}]*)\}/);
      if (named)
        for (const spec of named[1].split(",")) {
          const name = spec.trim().split(/\s+as\s+/)[0];
          if (name && !name.startsWith("type ")) found.add(`${module}#${name}`);
        }
      if (/\*\s+as\s+/.test(clause)) found.add(`${module}#*`);
      const def = clause
        .replace(/\{[^}]*\}/, "")
        .replace(/,/g, "")
        .trim();
      if (def && !def.startsWith("*")) found.add(`${module}#default`);
    }
    for (const m of text.matchAll(
      /import\(\s*"@astryxdesign\/core\/([^"]+)"\s*\)/g,
    ))
      if (!m[1].startsWith("locales/")) found.add(`${m[1]}#*`);
  };
  walk(src);
  return [...found].sort();
}
