// A production build of / against a fixed catalogue. Only this lab process replaces fetch:
// neither the deployed server nor the size reader knows how to substitute fixture data.
import { execFile } from "node:child_process";
import { createServer } from "node:http";
import { cpus } from "node:os";
import { promisify } from "node:util";

const titles = [
  "Winter Coat | 冬のコート",
  "Classic Suit · セット",
  "洋服セット",
  "星空のワンピース",
  "リボン付きセーター",
  "Sky blue dress",
];
const items = Array.from({ length: 300 }, (_, i) => {
  const id = i + 1;
  const date = new Date(Date.UTC(2026, 11, 1, -id)).toISOString();
  return {
    id,
    title: `${titles[id % titles.length]} ${id}`,
    author_name: `Atelier ${id % 35}`,
    author_uri: "https://example.test",
    price_jpy: (id % 13) * 100,
    likes: id,
    status: "ok",
    is_adult: false,
    published_at: date,
    scraped_at: date,
    features: ["ma", "liltoon"],
    media: [],
    linked_avatars: [{ slug: "shinano", en: "Shinano", ja: "しなの" }],
    categories: [],
    booth_tags: [],
    variations: [],
    translations: {},
  };
});

const api = "http://fixture.invalid";
function fixture(url) {
  const { origin, pathname, searchParams } = url;
  if (origin === "https://api.frankfurter.dev") return { rates: {} };
  if (origin !== api) return;
  switch (pathname) {
    case "/api/v1/avatars":
      return {
        items: [
          {
            slug: "shinano",
            en: "Shinano",
            ja: "しなの",
            item_count: items.length,
          },
        ],
      };
    case "/api/v1/categories":
      return { items: [] };
    case "/api/v1/items/facets":
      return {
        booth_categories: {},
        categories: {},
        features: { ma: items.length, liltoon: items.length },
        wider_counts: [],
      };
    case "/api/v1/items": {
      const page = Number(searchParams.get("page"));
      const per_page = Number(searchParams.get("per_page"));
      return {
        items: items.slice((page - 1) * per_page, page * per_page),
        total: items.length,
        page,
        per_page,
        total_pages: Math.ceil(items.length / per_page),
        semantic: "off",
        recognized: [],
        expanded_with: [],
        trace: [],
      };
    }
  }
}

const ticks = () =>
  cpus().reduce(
    ({ idle, total }, { times }) => ({
      idle: idle + times.idle,
      total: total + Object.values(times).reduce((a, b) => a + b),
    }),
    { idle: 0, total: 0 },
  );

process.env.API_ORIGIN = api;
process.env.NEXT_TELEMETRY_DISABLED = "1";
process.env.NODE_ENV = "production";
globalThis.fetch = async (input) => {
  const url = new URL(input.url ?? input);
  const data = fixture(url);
  if (!data) throw new Error(`No fixture for ${url.pathname}`);
  return Response.json(data);
};
const run = promisify(execFile);
const { default: next } = await import("next");
const app = next({ dev: false, hostname: "127.0.0.1" });
await app.prepare();
const handle = app.getRequestHandler();
const server = createServer((req, res) => {
  if (req.url === "/" || req.url.startsWith("/_next/static/"))
    return handle(req, res);
  res.writeHead(404).end();
});
try {
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const url = `http://127.0.0.1:${server.address().port}/`;
  for (let i = 0; i < 3; i++) {
    const before = ticks();
    const { stdout, stderr } = await run(process.execPath, [
      "tools/size.mjs",
      url,
      "--fixture",
    ]).catch((error) => {
      if (!error.stderr?.includes("over budget:")) throw error;
      process.exitCode = 1;
      return error;
    });
    const after = ticks();
    const load = 1 - (after.idle - before.idle) / (after.total - before.total);
    console.log(`Read ${i + 1}, CPU ${Math.round(load * 100)}%`);
    process.stdout.write(stdout);
    process.stderr.write(stderr);
  }
} finally {
  server.close();
  await app.close();
}
