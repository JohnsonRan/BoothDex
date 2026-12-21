import { expect, test } from "bun:test";

// Run the CLI with a fake transport: even a broken origin check cannot make a network request.
const measure = (url: string, html: string) => {
  const result = Bun.spawnSync([
    process.execPath,
    "-e",
    `process.argv = ["bun", "size.mjs", ${JSON.stringify(url)}, "--fixture"];
     globalThis.fetch = async url => {
       if (new URL(url).hostname !== "127.0.0.1") throw Error("unexpected request");
       return new Response(${JSON.stringify(html)});
     };
     await import(${JSON.stringify(new URL("./size.mjs", import.meta.url).href)});`,
  ]);
  expect(result.exitCode).not.toBe(0);
  return result.stderr.toString();
};

test("fixture reads refuse remote pages, empty catalogues and external chunks", () => {
  expect(measure("https://example.invalid/", "")).toContain("loopback");
  const local = "http://127.0.0.1:3100/";
  expect(measure(local, "<main>error</main>")).toContain("24 items");
  const tiles = Array.from(
    { length: 24 },
    (_, i) => `<div data-item="${i + 1}"></div>`,
  ).join("");
  expect(measure(local, tiles)).toContain("Missing fixture assets");
  expect(
    measure(
      local,
      `${tiles}<link rel="stylesheet" href="/page.css"><script src="https://example.invalid/page.js"></script>`,
    ),
  ).toContain("External fixture asset");
});
