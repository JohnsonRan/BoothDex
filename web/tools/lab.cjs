// Shared parts of the browser checks (loading-layout.cjs, motion.cjs, nav.cjs): Playwright, the slow-API proxy
// (slow-api.mjs) and the page geometry. Lab only: needs Playwright and a `next start` server with API_ORIGIN set to
// the proxy both at `next build` (the browser's /api rewrite is fixed then, next.config.ts) and at `next start` (the
// server's own reads). PLAYWRIGHT_CORE and CHROME point at a local Playwright and Chromium.
const { readdirSync } = require("node:fs");

function chrome() {
  if (process.env.CHROME) return process.env.CHROME;
  const dir = `${process.env.HOME}/.cache/ms-playwright`;
  const build = readdirSync(dir).find((d) => d.startsWith("chromium-"));
  const sub = readdirSync(`${dir}/${build}`).find((d) =>
    d.startsWith("chrome-linux"),
  );
  return `${dir}/${build}/${sub}/chrome`;
}

/** Requests the guard refused: a page under test reaches only the lab's own origin (counted for the final report). */
const refused = [];

/** The searches that take `q`: the items, the personal views, and the facets of each. */
const SEARCH =
  /^\/api\/v1\/(items|me\/favorites|me\/recommendations)(\/facets)?$/;

/**
 * Lets a request through only when it goes to a loopback host and cannot write or spend anything: no other host
 * (a check never sends test traffic to a real upstream), no item gallery (it counts a view and may read Booth), no
 * search with `q=` (it embeds the query through the AI provider) unless LAB_AI_OFF=1 says the API under test runs with
 * AI_BASE_URL at a closed port, where such a search embeds nothing and matches words only.
 */
const allowed = (raw) => {
  const u = new URL(raw);
  if (u.protocol === "data:" || u.protocol === "blob:") return true;
  if (!["127.0.0.1", "localhost"].includes(u.hostname)) return false;
  if (/^\/api\/v1\/items\/\d+\/images$/.test(u.pathname)) return false;
  if (process.env.LAB_AI_OFF === "1") return true;
  return !(SEARCH.test(u.pathname) && u.searchParams.has("q"));
};

process.on("exit", () =>
  console.log(
    `refused requests: ${refused.length}${refused.length ? ` ${[...new Set(refused.map((u) => new URL(u).origin + new URL(u).pathname))].slice(0, 5).join(" ")}` : ""}`,
  ),
);

const launch = async () => {
  const { chromium } = require(
    process.env.PLAYWRIGHT_CORE || "playwright-core",
  );
  const browser = await chromium.launch({
    executablePath: chrome(),
    args: ["--no-sandbox"],
  });
  const newContext = browser.newContext.bind(browser);
  browser.newContext = async (options) => {
    const context = await newContext(options);
    await context.route("**/*", (route) => {
      const url = route.request().url();
      if (allowed(url)) return route.continue();
      refused.push(url);
      return route.abort("blockedbyclient");
    });
    return context;
  };
  browser.newPage = async (options) =>
    (await browser.newContext(options)).newPage();
  return browser;
};

/** Sets the proxy's search delay (ms) and failure switch. */
async function lab(proxy, settings) {
  const q = new URLSearchParams(settings);
  await fetch(`${proxy}/__lab?${q}`);
}

/** Records layout shifts and every Element.animate call from the first script on. */
const RECORDER = () => {
  window.__shifts = [];
  window.__anims = [];
  new PerformanceObserver((list) => {
    for (const e of list.getEntries())
      window.__shifts.push({
        value: e.value,
        at: Math.round(e.startTime),
        input: e.hadRecentInput,
        nodes: e.sources.map(
          (s) =>
            `${s.node?.nodeName ?? "?"} "${(s.node?.textContent ?? "").slice(0, 12)}" ${Math.round(s.previousRect.x)},${Math.round(s.previousRect.y)} ${Math.round(s.previousRect.width)}w -> ${Math.round(s.currentRect.x)},${Math.round(s.currentRect.y)} ${Math.round(s.currentRect.width)}w`,
        ),
      });
  }).observe({ type: "layout-shift", buffered: true });
  // the refresh progress bar's state changes (catalog/refresh.tsx data-refresh), with their times
  window.__refresh = [];
  addEventListener("DOMContentLoaded", () =>
    new MutationObserver((list) => {
      for (const m of list)
        window.__refresh.push([
          performance.now(),
          m.target.getAttribute("data-refresh"),
        ]);
    }).observe(document.body, {
      subtree: true,
      attributeFilter: ["data-refresh"],
    }),
  );
  const animate = Element.prototype.animate;
  Element.prototype.animate = function (keyframes, options) {
    window.__anims.push({
      id: options?.id ?? "",
      tag: this.tagName,
      at: performance.now(),
    });
    return animate.call(this, keyframes, options);
  };
  // matches arrival.tsx: silhouettes count as seen only after two animation frames on screen
  window.__paintedPlaceholder = false;
  let armed = false;
  const checkPlaceholder = () => {
    if (armed || window.__paintedPlaceholder) return;
    if (!document.querySelector("[data-placeholder]")) return;
    armed = true;
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        armed = false;
        if (document.querySelector("[data-placeholder]"))
          window.__paintedPlaceholder = true;
      });
    });
  };
  new MutationObserver(checkPlaceholder).observe(document, {
    childList: true,
    subtree: true,
  });
  addEventListener("DOMContentLoaded", checkPlaceholder, { once: true });
};

/**
 * Boxes (document coordinates) of the frame and of the tiles on the first screen: the header, the title row,
 * the count (in the filter row's readout), the search field, the avatar strip, every control button above the
 * grid (by name), and per tile its cover, title, shop and price.
 */
const GEOMETRY = () => {
  const box = (el) => {
    if (!el) return null;
    const r = el.getBoundingClientRect();
    return { x: r.x, y: r.y + scrollY, w: r.width, h: r.height };
  };
  const main = document.querySelector("main") ?? document.body;
  const h1 = main.querySelector("h1");
  const grid = main.querySelector(".astryx-grid");
  const results = grid?.parentElement ?? null;
  const out = {
    // the top bar (logo and end actions), then the page header
    topBar: box(document.querySelector("nav")),
    header: box(h1?.parentElement?.parentElement),
    titleRow: box(h1?.parentElement),
    title: box(h1),
  };
  // streaming leaves <template> markers beside a pending boundary's fallback
  const elements = (el) =>
    [...(el?.children ?? [])].filter((c) => c.tagName !== "TEMPLATE");
  out.count = box(elements(main.querySelector("[data-readout]"))[0]);
  // the field's slot, the same box before and after its tokens' code is here (search-box.tsx); the input inside
  // starts after the tokens, and the slot sits in the band, outside <main>
  out.search = box(document.querySelector(".filter-search"));
  out.avatars = box(main.querySelector('[aria-roledescription="carousel"]'));
  const top = results ? results.getBoundingClientRect().top : Infinity;
  // keyed by the button's name (digits folded, so "+2" and "+3" are one), not by its place in the row: the "+N" fold
  // trigger appears at hydration, which would renumber every control after it
  const seen = {};
  [...main.querySelectorAll("button")]
    .filter(
      (b) =>
        b.getBoundingClientRect().bottom < top &&
        b.checkVisibility() &&
        !b.closest('[aria-roledescription="carousel"]'),
    )
    .forEach((b) => {
      const name = (b.ariaLabel || b.textContent || "")
        .trim()
        .replace(/\d+/g, "#");
      seen[name] = (seen[name] ?? 0) + 1;
      out[`control ${name} ${seen[name]}`] = box(b);
    });
  out.results = box(results);
  out.notesOffset =
    grid?.previousElementSibling && results
      ? grid.getBoundingClientRect().top - results.getBoundingClientRect().top
      : 0;
  out.grid = box(grid);
  const tiles = grid
    ? elements(grid).filter((t) => t.getBoundingClientRect().top < innerHeight)
    : [];
  tiles.forEach((t, i) => {
    out[`tile${i}`] = box(t);
    out[`tile${i}.cover`] = box(t.children[0]);
    const text = t.children[1]?.children ?? [];
    // title, shop row (icon and name), price row (price and favourite button)
    ["title", "shop", "price"].forEach((part, n) => {
      out[`tile${i}.${part}`] = box(text[n]);
    });
  });
  const firstTop = tiles[0]?.getBoundingClientRect().top;
  out.perRow = tiles.filter(
    (t) => t.getBoundingClientRect().top === firstTop,
  ).length;
  out.placeholder = !!main.querySelector("[data-placeholder]");
  out.images = grid ? grid.querySelectorAll("img").length : 0;
  return out;
};

/** Differences above `tolerance` px between two GEOMETRY results; the count's width is its text's. */
function compare(a, b, tolerance = 2) {
  const bad = [];
  let worst = 0;
  const loadingNotes = b.notesOffset ?? 0;
  if (Math.abs(loadingNotes) > tolerance) {
    worst = Math.max(worst, Math.abs(loadingNotes));
    bad.push(`notesOffset (loading) ${loadingNotes.toFixed(1)}`);
  }
  const readyNotes = a.notesOffset ?? 0;
  for (const [k, va] of Object.entries(a)) {
    if (!va || typeof va !== "object") continue;
    const vb = b[k];
    if (!vb) {
      // a control with no counterpart appeared inside a place the loading frame already holds (the fold trigger at
      // hydration): the real shift is judged by the layout-shift entries and by every box that does have one
      if (
        (!k.startsWith("tile") || k.includes(".")) &&
        !k.startsWith("control ")
      )
        bad.push(`${k}: missing`);
      continue;
    }
    const offset = k === "grid" || k.startsWith("tile") ? readyNotes : 0;
    for (const axis of ["x", "y", "w", "h"]) {
      // the count's width is its text's; the grid and results container grow with the results below the first screen
      if (
        (k === "count" && axis === "w") ||
        ((k === "grid" || k === "results") && axis === "h")
      )
        continue;
      const ay = va[axis] - (axis === "y" ? offset : 0);
      const d = Math.abs(ay - vb[axis]);
      worst = Math.max(worst, d);
      if (d > tolerance)
        bad.push(
          axis === "y" && offset
            ? `${k}.${axis} ${ay.toFixed(1)} (${va[axis].toFixed(1)} - notes ${offset.toFixed(1)}) -> ${vb[axis].toFixed(1)}`
            : `${k}.${axis} ${va[axis].toFixed(1)} -> ${vb[axis].toFixed(1)}`,
        );
    }
  }
  if (a.perRow !== b.perRow) bad.push(`perRow ${a.perRow} -> ${b.perRow}`);
  return { worst, bad };
}

/** Scrolls down by wheel, as a visitor would, until the address bar names results page `n` (result-pages.tsx). */
async function scrollToPage(p, n) {
  const spot = await p.evaluate(() => {
    const r = document.querySelector(".astryx-grid")?.getBoundingClientRect();
    const x = r ? r.x + r.width / 2 : innerWidth / 2;
    const y = r ? Math.max(r.top + 40, innerHeight / 2) : innerHeight / 2;
    return {
      x: Math.min(Math.max(x, 1), innerWidth - 1),
      y: Math.min(Math.max(y, 1), innerHeight - 1),
    };
  });
  await p.mouse.move(spot.x, spot.y);
  const page = () => Number(new URL(p.url()).searchParams.get("page") ?? 1);
  for (let i = 0; i < 600 && page() < n; i++) {
    await p.mouse.wheel(0, 600);
    await p.waitForTimeout(60);
  }
}

/**
 * Whether the page streams its count and results behind silhouettes: only a text search does
 * (home-screen.tsx, Pending); any other page arrives with them in one paint. A URL with `q` needs LAB_AI_OFF=1.
 */
const streams = (url) => {
  const q = new URL(url).searchParams.get("q");
  if (q && process.env.LAB_AI_OFF !== "1")
    throw new Error(
      "a URL with q needs LAB_AI_OFF=1 and an API with AI_BASE_URL at a closed port",
    );
  return !!q;
};

module.exports = {
  streams,
  launch,
  refused,
  lab,
  RECORDER,
  GEOMETRY,
  compare,
  scrollToPage,
};
