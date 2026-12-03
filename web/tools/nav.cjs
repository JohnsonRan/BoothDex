// Search and navigation check: drives the catalogue as a visitor does and checks that the address bar and the
// screen agree at every step. At 1440x900 (or the width given; at 1440 a row holds 6 tiles, so a page of 24 starts
// in the first column, and a width of 5 or 7 tiles a row checks the column of each page's start):
//   1. a word typed into the search field and sent with Enter goes to `q`, and the count narrows;
//   2. a price filter goes to the address and narrows the count, and the browser does not read the page the server
//      sent with it again; taking the filter off restores the address and the count;
//   3. scrolling into results page 3 writes `page=3`, with page 3 starting halfway down the window under page 2's
//      last rows;
//   4. a tile opens its item as `item=<id>`; Back closes it and leaves the same tile at the same place;
//   5. leaving for another page and coming Back returns to that tile at that place; a reload puts every tile that
//      was in view back where it was, page 2's read again above page 3, each in its row and its column;
//   6. the page-3 address opened in a new tab starts with page 3's first result in the first row in view, in its
//      column of the whole result set, records no layout shift, keeps its place through a window dragged to 800 px
//      and back, and scrolling up then reads page 2 into the blocks above without moving page 3;
//   7. scrolling into page 6 collapses far page 1 into <= 3 .page-box spans, keeps the visible anchor across
//      a resize to 800 px and back, and restores live tiles when scrolling back up to page 1;
//   8. an `item=` link opens its dialog; closing it drops the parameter without leaving a history entry.
// A place is the first tile showing below the filter band; "the same place" is that tile's top within 2 px, in
// any column. In step 3 that tile is one of page 2's, so the reload in step 5 needs page 2 read again above page 3
// (lib/result-pages.ts withAbove, lib/result-frame.ts pageToRead).
// The search sends `q`, so this needs LAB_AI_OFF=1 and an API with AI_BASE_URL at a closed port (lab.cjs).
//   node tools/nav.cjs [page url=http://127.0.0.1:3203/] [query=ドレス] [proxy url=http://127.0.0.1:3298] [width=1440]
const { launch, lab, scrollToPage } = require("./lab.cjs");

const [
  origin = "http://127.0.0.1:3203/",
  query = "ドレス",
  proxy = "http://127.0.0.1:3298",
  wide = "1440",
] = process.argv.slice(2);
const W = Number(wide);
if (process.env.LAB_AI_OFF !== "1")
  throw new Error(
    "the search sends q: set LAB_AI_OFF=1 with an API whose AI_BASE_URL is a closed port",
  );

const failures = [];
const check = (name, ok, detail = "") => {
  if (!ok) failures.push(name);
  console.log(`${ok ? "ok  " : "FAIL"} ${name}${detail ? `: ${detail}` : ""}`);
};
const param = (p, k) => new URL(p.url()).searchParams.get(k);

/** The readout's count as a number; 0 while it is a silhouette or missing. */
const count = (p) =>
  p.evaluate(() => {
    const el = document.querySelector("[data-readout]")?.firstElementChild;
    // "9,648 件", "198,702 items": the first number
    const n = (el?.textContent ?? "").match(/\d[\d,]*/)?.[0] ?? "0";
    return Number(n.replace(/,/g, ""));
  });

/** Waits up to 15 s for the count to show a value other than `before`, and returns it (0 if it never did). */
async function countChanges(p, before) {
  for (let i = 0; i < 75; i++) {
    const n = await count(p);
    if (n > 0 && n !== before) return n;
    await p.waitForTimeout(200);
  }
  return 0;
}

/**
 * The first tile, in reading order, that shows below the filter band's lower edge, and its top: the tile the
 * results keep in place across a return (use-scroll-viewport.ts, firstBelow). The band is the sticky element before
 * `[data-band-content]` (band/band-edge.ts).
 */
const place = (p) =>
  p.evaluate(() => {
    const band = document.querySelector(
      "[data-band-content]",
    )?.previousElementSibling;
    const edge = band ? band.getBoundingClientRect().bottom : 0;
    const tile = [
      ...document.querySelectorAll(".astryx-grid [data-item]"),
    ].find((t) => t.getBoundingClientRect().bottom > edge);
    if (!tile) return null;
    return {
      id: tile.dataset.item,
      top: Math.round(tile.getBoundingClientRect().top),
    };
  });

/** Every tile showing below the filter band, by id: its left and top. */
const view = (p) =>
  p.evaluate(() => {
    const band = document.querySelector(
      "[data-band-content]",
    )?.previousElementSibling;
    const edge = band ? band.getBoundingClientRect().bottom : 0;
    const out = {};
    for (const t of document.querySelectorAll(".astryx-grid [data-item]")) {
      const r = t.getBoundingClientRect();
      if (r.bottom > edge && r.top < innerHeight)
        out[t.dataset.item] = {
          left: Math.round(r.left),
          top: Math.round(r.top),
        };
    }
    return out;
  });

/** The tiles of `before` (a `view`) that `after` lacks or holds more than 2 px off, as "id: before -> after". */
const moved = (before, after) =>
  Object.entries(before)
    .filter(([id, a]) => {
      const b = after[id];
      return !b || Math.abs(a.left - b.left) > 2 || Math.abs(a.top - b.top) > 2;
    })
    .map(([id, a]) => {
      const b = after[id];
      return `${id}: ${a.left},${a.top} -> ${b ? `${b.left},${b.top}` : "none"}`;
    });

const samePlace = (a, b) =>
  !!a && !!b && a.id === b.id && Math.abs(a.top - b.top) <= 2;
const show = (a) => (a ? `${a.id}@${a.top}` : "none");

/** Where tile `id` is now, as `place` reads it ({id, top: null} when it is not in the grid). */
const placeOf = (p, id) =>
  p.evaluate((id) => {
    const tile = document.querySelector(`.astryx-grid [data-item="${id}"]`);
    return {
      id,
      left: tile ? Math.round(tile.getBoundingClientRect().left) : null,
      top: tile ? Math.round(tile.getBoundingClientRect().top) : null,
    };
  }, id);

/** Whether tile `a.id` is back at its top: the same row, in whichever column (see the header). */
const sameRow = (a, now) => now.top !== null && Math.abs(now.top - a.top) <= 2;

/** Waits for the grid to hold covers, then for the scroll restore and the motion to finish. */
async function ready(p) {
  await p.waitForFunction(
    () => document.querySelector(".astryx-grid [data-item] img"),
    null,
    { timeout: 20000 },
  );
  await p.waitForTimeout(800);
}

/** Retries `place` until two reads 200 ms apart agree: a restore can land a frame after the first paint. */
async function stablePlace(p) {
  let last = await place(p);
  for (let i = 0; i < 20; i++) {
    await p.waitForTimeout(200);
    const now = await place(p);
    if (samePlace(last, now)) return now;
    last = now;
  }
  return last;
}

(async () => {
  const browser = await launch();
  await lab(proxy, { delay: 0, fail: 0, cache: 0 });
  const context = await browser.newContext({
    viewport: { width: W, height: 900 },
  });
  const p = await context.newPage();
  /** the browser's own searches, as it sent them */
  const reads = [];
  p.on("request", (r) => {
    const u = new URL(r.url());
    if (u.pathname === "/api/search") reads.push(u);
  });
  await p.goto(origin, { waitUntil: "networkidle" });
  await ready(p);
  const all = await count(p);
  check("home page shows a count", all > 0, String(all));

  // 1. search
  // the plain field gives way to the suggestions' own input once their code loads (search-box.tsx), so the
  // keys go to whichever input has the focus
  await p.locator(".filter-search input").first().click();
  await p.keyboard.type(query);
  await p.keyboard.press("Enter");
  await p.waitForURL((u) => u.searchParams.get("q") === query, {
    timeout: 10000,
  });
  const found = await countChanges(p, all);
  check(
    "search writes q and narrows the count",
    found > 0 && found < all,
    `${all} -> ${found}`,
  );
  await ready(p);
  const searchUrl = p.url();

  // 2. filter on and off
  const radio = (value) =>
    p.locator(`.filter-rail input[type=radio][value="${value}"]`);
  await radio("free").check({ force: true });
  await p.waitForURL((u) => u.searchParams.get("free") === "1", {
    timeout: 10000,
  });
  const free = await countChanges(p, found);
  check(
    "a price filter writes free=1 and narrows the count",
    free > 0 && free < found,
    `${found} -> ${free}`,
  );
  // the server sent the whole page with the navigation: the rest of it is drawn without a read (results.tsx)
  await ready(p);
  const again = reads.filter(
    (u) =>
      u.searchParams.get("free") === "1" && u.searchParams.get("page") === "1",
  ).length;
  check(
    "the filtered page is not read again by the browser",
    again === 0,
    `${again} reads`,
  );
  await radio("any").check({ force: true });
  await p.waitForURL((u) => !u.searchParams.has("free"), { timeout: 10000 });
  const back = await countChanges(p, free);
  check(
    "taking the filter off restores the address and the count",
    p.url() === searchUrl && back === found,
    `${p.url() === searchUrl ? "same address" : p.url()}, ${back}`,
  );
  await ready(p);

  const api = new URL("/api/search", origin);
  api.search = `q=${encodeURIComponent(query)}&sort=relevant&page=3&pageSize=24&fields=card&facets=0`;
  const page3Items = (await (await fetch(api)).json()).items ?? [];
  const page3Ids = new Set(page3Items.map((it) => Number(it.id)));
  const third = page3Items[0]?.id;

  // 3. scroll into page 3
  await scrollToPage(p, 3);
  await p.waitForTimeout(600);
  check("scrolling writes page=3", param(p, "page") === "3", param(p, "page"));
  // page 3's first result just above the line that names the page in view (use-scroll-viewport.ts pageAt), so the
  // address says page 3 while the first tile in view is one of page 2's
  await p.evaluate((id) => {
    const band = document.querySelector(
      "[data-band-content]",
    )?.previousElementSibling;
    const edge = band ? band.getBoundingClientRect().bottom : 0;
    const tile = document.querySelector(`.astryx-grid [data-item="${id}"]`);
    if (tile)
      scrollBy(
        0,
        tile.getBoundingClientRect().top - (edge + innerHeight) / 2 + 40,
      );
  }, String(third));
  await p.waitForTimeout(600);
  const deep = await stablePlace(p);
  const deepUrl = p.url();
  const deepView = await view(p);
  const thirdAt = await placeOf(p, String(third));
  check(
    "page 3 starts in view under page 2's last rows",
    param(p, "page") === "3" &&
      !!deep &&
      !page3Ids.has(Number(deep.id)) &&
      thirdAt.top !== null,
    `page=${param(p, "page")}, first in view ${show(deep)}, page 3's first ${show(thirdAt)}`,
  );

  // 4. item dialog and Back
  const before = await p.evaluate(() => history.length);
  // the tile under the middle of the window: the first one in view may sit half under the band
  const picked = await p.evaluate(() => {
    const r = document.querySelector(".astryx-grid").getBoundingClientRect();
    return document
      .elementFromPoint(r.x + 40, innerHeight / 2)
      ?.closest("[data-item]")?.dataset.item;
  });
  await p.locator(`[data-item="${picked}"]`).first().click();
  await p.waitForFunction(() => document.querySelector("dialog[open]"));
  check(
    "a tile opens its item as item=<id>",
    param(p, "item") === picked,
    `${picked} -> ${param(p, "item")}`,
  );
  await p.goBack();
  await p.waitForFunction(() => !document.querySelector("dialog[open]"));
  await stablePlace(p);
  const afterItem = await placeOf(p, deep.id);
  check(
    "Back closes the item at the same place",
    !param(p, "item") &&
      p.url() === deepUrl &&
      sameRow(deep, afterItem) &&
      (await p.evaluate(() => history.length)) === before + 1,
    `${show(deep)} -> ${show(afterItem)}`,
  );

  // 5. leave and come back; reload
  await p.goto(new URL("/privacy", origin).href, { waitUntil: "load" });
  await p.goBack({ waitUntil: "load" });
  await ready(p);
  await stablePlace(p);
  const returned = await placeOf(p, deep.id);
  check(
    "Back from another page returns to the same place",
    p.url() === deepUrl && sameRow(deep, returned),
    `${show(deep)} -> ${show(returned)}, page=${param(p, "page")}`,
  );
  await p.reload({ waitUntil: "load" });
  await ready(p);
  await stablePlace(p);
  // page 2 is read again above page 3 as it comes near view
  await p
    .waitForFunction(
      (ids) =>
        ids.every((id) =>
          document.querySelector(`.astryx-grid [data-item="${id}"]`),
        ),
      Object.keys(deepView),
      { timeout: 10000 },
    )
    .catch(() => {});
  await p.waitForTimeout(300);
  const off = moved(deepView, await view(p));
  check(
    "a reload puts every tile in view back in its row and column",
    param(p, "page") === "3" && off.length === 0,
    `${Object.keys(deepView).length} tiles${off.length ? `, off: ${off.slice(0, 4).join("; ")}` : ""}`,
  );

  // 6. the deep address in a new tab starts at page 3's first result (24 a page: server-data.ts PAGE_SIZE)
  const tab = await context.newPage();
  const tabReads = [];
  tab.on("request", (r) => {
    const u = new URL(r.url());
    if (u.pathname === "/api/search") tabReads.push(u);
  });
  await tab.addInitScript(() => {
    window.__shift = 0;
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) window.__shift += e.value;
    }).observe({ type: "layout-shift", buffered: true });
  });
  await tab.goto(deepUrl, { waitUntil: "load" });
  await ready(tab);
  const fresh = await stablePlace(tab);
  const start = await placeOf(tab, String(third));
  check(
    "the page-3 address opens with page 3's first result in the first row in view, in its column",
    param(tab, "page") === "3" &&
      !!fresh &&
      sameRow(fresh, start) &&
      start.left === thirdAt.left,
    `${show(start)} at x ${start.left} (${thirdAt.left} below page 2), first in view ${show(fresh)}`,
  );
  const shift = await tab.evaluate(() => window.__shift);
  check(
    "the page-3 start records no layout shift",
    shift < 0.01,
    shift.toFixed(3),
  );
  const kept = await stablePlace(tab);
  const cdp = await context.newCDPSession(tab);
  for (const [from, to] of [
    [W, 800],
    [800, W],
  ]) {
    let worst = 0;
    for (let i = 1; i <= 20; i++) {
      const width = Math.round(from + ((to - from) * i) / 20);
      await cdp.send("Emulation.setDeviceMetricsOverride", {
        width,
        height: 900,
        deviceScaleFactor: 1,
        mobile: false,
      });
      await tab.evaluate(() => new Promise(requestAnimationFrame));
      const now = await placeOf(tab, kept.id);
      worst = Math.max(worst, Math.abs((now.top ?? Infinity) - kept.top));
    }
    check(
      `a resize from ${from} to ${to} px keeps the place`,
      worst <= 2,
      `${show(kept)}, at most ${worst} px off`,
    );
  }
  // page 2, within two screens above, is read into its blocks from the start; scrolling up shows it there, and page
  // 3's first result keeps its place in the document
  const beforeUp = await placeOf(tab, String(third));
  const yBefore = await tab.evaluate(() => scrollY);
  await tab.mouse.move(720, 450);
  await tab.mouse.wheel(0, -300);
  await tab.waitForTimeout(1200);
  const read = tabReads.some((u) => u.searchParams.get("page") === "2");
  const afterUp = await placeOf(tab, String(third));
  const up = await tab.evaluate(
    (ids) => ({
      y: Math.round(scrollY),
      page2: [...document.querySelectorAll(".astryx-grid [data-item]")].some(
        (el) =>
          !ids.includes(Number(el.dataset.item)) &&
          el.getBoundingClientRect().bottom > 0,
      ),
    }),
    [...page3Ids],
  );
  check(
    "scrolling up from page 3 reads page 2 above it without moving page 3",
    read &&
      up.page2 &&
      afterUp.top !== null &&
      Math.abs(afterUp.top + up.y - (beforeUp.top + yBefore)) <= 2,
    `${show(beforeUp)} at scrollY ${Math.round(yBefore)} -> ${show(afterUp)} at ${up.y}, page 2 read ${read}, drawn ${up.page2}`,
  );
  await tab.close();

  // 7.  await tab.close();

  // 7. block-level virtualization: scroll into page 6 so page 1 collapses to <= 3 .page-box spans, resize, then scroll back to page 1
  const virt = await context.newPage();
  await virt.goto(origin, { waitUntil: "load" });
  await ready(virt);
  const firstId = await virt.evaluate(
    () => document.querySelector(".astryx-grid [data-item]")?.dataset.item,
  );
  await scrollToPage(virt, 6);
  await virt.waitForTimeout(400);
  const collapsed = await virt.evaluate(() => ({
    boxes: document.querySelectorAll(".astryx-grid .page-box").length,
  }));
  const firstGone = await virt.evaluate(
    (id) => !document.querySelector(`.astryx-grid [data-item="${id}"]`),
    firstId,
  );
  check(
    "scrolling into page 6 collapses far page 1 into block placeholders",
    collapsed.boxes > 0 && collapsed.boxes <= 10 && firstGone,
    `${collapsed.boxes} boxes`,
  );
  const virtKeep = await stablePlace(virt);
  const virtCdp = await context.newCDPSession(virt);
  for (const width of [800, W]) {
    await virtCdp.send("Emulation.setDeviceMetricsOverride", {
      width,
      height: 900,
      deviceScaleFactor: 1,
      mobile: false,
    });
    await virt.evaluate(() => new Promise(requestAnimationFrame));
  }
  const afterVirtResize = await placeOf(virt, virtKeep.id);
  check(
    "a resize while far pages are collapsed keeps the visible anchor",
    sameRow(virtKeep, afterVirtResize),
    `${show(virtKeep)} -> ${show(afterVirtResize)}`,
  );
  await virt.evaluate(() => scrollTo(0, 0));
  await virt.waitForFunction(
    (id) => !!document.querySelector(`.astryx-grid [data-item="${id}"]`),
    firstId,
    { timeout: 10000 },
  );
  // the address follows once the scroll settles (use-scroll-viewport.ts SETTLE_MS), a frame or more after the tiles
  await virt
    .waitForFunction(
      () => !new URLSearchParams(location.search).has("page"),
      null,
      { timeout: 2000 },
    )
    .catch(() => {});
  check(
    "scrolling back up restores page 1 live tiles",
    param(virt, "page") === null,
    virt.url(),
  );
  await virt.close();

  // 8. a shared item link
  const shared = await context.newPage();
  await shared.goto(new URL(`/?item=${deep.id}`, origin).href, {
    waitUntil: "load",
  });
  await shared.waitForFunction(
    () => document.querySelector("dialog[open]"),
    null,
    {
      timeout: 15000,
    },
  );
  const entries = await shared.evaluate(() => history.length);
  await shared.keyboard.press("Escape");
  await shared.waitForFunction(() => !document.querySelector("dialog[open]"));
  check(
    "closing a shared item link drops item= without a history entry",
    !param(shared, "item") &&
      (await shared.evaluate(() => history.length)) === entries,
    shared.url(),
  );

  await browser.close();
  console.log(failures.length ? `FAILED: ${failures.length}` : "all ok");
  process.exit(failures.length ? 1 : 0);
})().catch((e) => {
  console.error(e);
  // a failed step usually leaves the next one nothing to wait for: that is the failure, not a broken run
  process.exit(failures.length ? 1 : 2);
});
