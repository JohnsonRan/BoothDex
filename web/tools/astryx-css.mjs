// Writes node_modules/.cache/astryx.css: Astryx's stylesheet without the rules of components the site does not use.
// Astryx ships one stylesheet for every component and has no setting to leave any out. Its rules are atomic: each
// hangs on a class such as `.x78zum5`, and a component's module names its classes as literals. A bundle of what the
// site imports, tree-shaken as the site's own build is, therefore names every class a page can carry.
// `bun run build` runs this first and points next.config.ts at the result through ASTRYX_CSS. `next dev` and a bare
// `next build` load the whole stylesheet, so a component added while the dev server runs is never unstyled.
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import postcss from "postcss";
import { astryxImports } from "./astryx-imports.mjs";

const web = join(import.meta.dirname, "..");
const dist = join(web, "node_modules/@astryxdesign/core/dist");

/** @param {string} text a selector or a stylesheet */
const atomicClasses = (text) =>
  Array.from(text.matchAll(/\.(x[0-9a-z]+)(?![\w-])/g), (m) => m[1]);

/** @param {string} code */
const words = (code) => new Set(code.match(/\bx[0-9a-z]+\b/g));

/**
 * The words in the bundled code of these Astryx exports, their classes among them.
 * @param {string[]} imports as astryxImports lists them
 */
export async function usedWords(imports) {
  const entry = join(web, "astryx-css-entry.js");
  const code = imports.map((spec, i) => {
    const [module, name] = spec.split("#");
    const what = name === "*" ? `* as a${i}` : `{ ${name} as a${i} }`;
    return `export ${what} from "@astryxdesign/core/${module}";`;
  });
  const { outputs } = await Bun.build({
    entrypoints: [entry],
    files: { [entry]: code.join("\n") },
    external: ["react", "react-dom"],
    minify: { syntax: true },
  });
  return words((await Promise.all(outputs.map((o) => o.text()))).join("\n"));
}

/**
 * Drops each selector that needs a class not in `used`. Only classes outside parentheses are needed for a match: one
 * inside `:not()` or `:is()` may be absent. Selectors without an atomic class stay.
 * @param {string} css
 * @param {Set<string>} used
 */
export function prune(css, used) {
  const root = postcss.parse(css);
  /** @param {string} selector */
  const needed = (selector) => {
    let depth = 0;
    let outside = "";
    for (const c of selector) {
      if (c === "(") depth++;
      else if (c === ")") depth--;
      else if (!depth) outside += c;
    }
    return atomicClasses(outside);
  };
  root.walkRules((rule) => {
    const kept = rule.selectors.filter((s) =>
      needed(s).every((c) => used.has(c)),
    );
    if (kept.length === rule.selectors.length) return;
    if (kept.length) {
      rule.selectors = kept;
      return;
    }
    let empty = /** @type {import("postcss").ChildNode} */ (rule);
    while (empty.parent?.type === "atrule" && empty.parent.nodes?.length === 1)
      empty = empty.parent;
    empty.remove();
  });
  return root.toString();
}

/**
 * The share of the stylesheet's atomic classes that no Astryx module names. A few are left over from Astryx's own
 * tests; many would mean its modules no longer hold class names as literals, and pruning would cut rules in use.
 * @param {string} css
 * @param {Set<string>} named
 */
export function unnamedShare(css, named) {
  const classes = [...new Set(atomicClasses(css))];
  return classes.filter((c) => !named.has(c)).length / classes.length;
}

if (import.meta.main) {
  const css = readFileSync(join(dist, "astryx.css"), "utf8");
  const modules = readdirSync(dist, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".js"))
    .map((file) => readFileSync(join(dist, file), "utf8"));
  const unnamed = unnamedShare(css, words(modules.join("\n")));
  // 0.5 % in Astryx 0.7.36; NaN when no class matches, which also fails
  if (!(unnamed < 0.02))
    throw new Error(
      `astryx-css: Astryx's modules do not name ${(unnamed * 100).toFixed(1)} % of its stylesheet's classes; check how it writes class names before pruning`,
    );
  const pruned = prune(css, await usedWords(astryxImports(join(web, "src"))));
  const out = join(web, "node_modules/.cache/astryx.css");
  mkdirSync(dirname(out), { recursive: true });
  writeFileSync(out, pruned);
  const count = (/** @type {string} */ text) =>
    new Set(atomicClasses(text)).size;
  console.log(`astryx-css: ${count(pruned)} of ${count(css)} classes`);
}
