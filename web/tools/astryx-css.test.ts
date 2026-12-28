import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { Button } from "@astryxdesign/core/Button";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { prune, unnamedShare, usedWords } from "./astryx-css.mjs";
import { astryxImports } from "./astryx-imports.mjs";

const web = join(import.meta.dir, "..");
const css = readFileSync(
  join(web, "node_modules/@astryxdesign/core/dist/astryx.css"),
  "utf8",
);

test("prune drops only the selectors that need an unused class", () => {
  const used = new Set(["x1a"]);
  const kept = (text: string) => prune(text, used).replace(/\s+/g, "");
  expect(kept(".x1a{top:0}.x1b{top:1px}")).toBe(".x1a{top:0}");
  expect(kept(".x1b,.x1a:hover{top:0}")).toBe(".x1a:hover{top:0}");
  expect(kept(".x1a.x1b{top:0}")).toBe("");
  // a class inside parentheses may be absent from a page the rule still applies to
  expect(kept(".x1a:not(.x1b){top:0}")).toBe(".x1a:not(.x1b){top:0}");
  expect(kept(".astryx-card,.x-default-marker,:root{top:0}")).toBe(
    ".astryx-card,.x-default-marker,:root{top:0}",
  );
  expect(kept("@layer a{@media print{.x1b{top:0}}.x1a{top:0}}")).toBe(
    "@layera{.x1a{top:0}}",
  );
});

test("a component the site does not import loses its rules, and importing it brings them back", async () => {
  const imports = astryxImports(join(web, "src"));
  expect(imports).not.toContain("Calendar#Calendar");
  const site = prune(css, await usedWords(imports));
  const more = prune(css, await usedWords([...imports, "Calendar#Calendar"]));
  expect(site.length).toBeLessThan(more.length);
  expect(more.length).toBeLessThan(css.length);
});

test("every class a rendered component carries keeps its rules", async () => {
  const used = await usedWords(["Button#Button"]);
  const html = renderToStaticMarkup(createElement(Button, { label: "Save" }));
  const classes = Array.from(html.matchAll(/class="([^"]+)"/g), (m) =>
    m[1].split(" "),
  )
    .flat()
    .filter((c) => css.includes(`.${c}`) && /^x[0-9a-z]+$/.test(c));
  expect(classes.length).toBeGreaterThan(10);
  for (const c of classes) expect(used, c).toContain(c);
});

test("a stylesheet whose classes the modules do not name is told apart", () => {
  expect(unnamedShare(".x1a{}.x1b{}", new Set(["x1a"]))).toBe(0.5);
  expect(unnamedShare(".a{}", new Set())).toBeNaN();
});
