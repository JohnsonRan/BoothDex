// Size budget for the home page's first load (modelled on doona's apps/lite/tools/size.mjs): gzip level 9 bytes
// of the HTML of `/` and of every script and stylesheet it references. The page is rendered per request, so this
// reads a running production server: `bun run build && bun run start`, then `bun run check:size [url]`.
// Lighthouse's simulated mobile load is bound by these bytes (docs/TEMPLATE-MAP.md, .shots/HANDOFF.md).
import { gzipSync } from "node:zlib";

const page = new URL(process.argv[2] ?? "http://127.0.0.1:3100/");
// Bytes after gzip -9, from the measured build plus ~2 % (the HTML ~10 %: it carries live titles).
// Measured 2026-11-06 (HTML 49,937, JS 362,176, CSS 42,979; master: 7,981 / 287,456 / 18,400). After the filter
// row, the item dialog's host and the account (session, delegated favourites, viewed marks): JS 410,604; with the
// browser given only the visitor's dictionary (HTML carries it: 57,004) and on-demand icons and Banner: 396,116.
// Perf run 3: the later tiles fetched by the browser, the pager loaded on demand (gone with the endless grid below),
// one name per avatar: HTML 43,684, JS 388,417, CSS 43,262. Upstream's additions since the Astryx merge (JS
// 396,491, CSS 44,116) and the endless grid that replaced the pager: JS 397,557, CSS 44,265, held to the next 500
// and 250 B (owner, 2026-11-08).
// The sticky filter band, the folding avatar strip and the pages above a deep start: JS 399,319, CSS 44,327,
// held to the next 500 B as before. The deep start's first paint, with the strip's earlier design: JS 400,319,
// CSS 44,409, held to the next 500 B (owner, 2026-11-08). One strip shrinking with the scroll and the boxes'
// painted silhouettes: JS 400,918, CSS 44,958, held to the next 500 B as before. The review fixes (tiles redrawn
// after a settings change, the band's edge set as it attaches, Astryx parts for the boxes): JS 401,132, held to
// the next 500 B as before. The strip's cards morphing into chips, kept shrunk through a filter change: JS 403,120,
// CSS 45,330, held to the next 500 B as before. The account's view counts and favourites since then: JS 408,480; the
// filter sidebar, its code loaded only where it is shown (the lazy import still costs 1,366 B: its components are
// shared with other lazy surfaces, which splits a chunk of loaders into the first load): JS 409,846, CSS 45,367,
// held to the next 500 B (owner, 2026-11-11). The language, currency and sort menus' code loaded after the page,
// their buttons drawn by the server as before: JS 395,598, the budget kept for what comes next (owner, 2026-11-11).
// The filter sidebar shown by default, drawn by the server (HTML 47,500-49,000 over 7 reads, with the toolbar's row
// 44,100), the dialogs' fading lower edge (CSS 45,503) and the presses kept for late menus and hearts (JS 396,067):
// HTML to 49,500 and CSS to 45,750 (owner, 2026-11-12). Astryx 0.7.15, its motion, gesture and layer code in the
// modules the frame and the filter rail use (HTML 50,696, JS 497,886, CSS 49,895 with the API; 0.7.8 read HTML
// 48,677 on the same data): HTML to 51,500, JS to 498,000, CSS to 50,000 (owner, 2026-11-13). The chunks the
// page preloads, counted from then on (three, the filter rail's among them): the same code read JS 495,444 without them
// and 520,593 with them, and 520,618 with the rail handle's value text: JS to 521,000 (owner, 2026-11-13). Astryx
// 0.7.16 (JS 520,914 to 523,999, CSS 49,901 to 50,561 on the same host; the layer, menu and tooltip fixes and the
// forced-colors edges) and the refresh bar's code loaded after the page (JS 521,999): JS to 522,500, CSS to
// 50,750 (owner, 2026-11-14). The HTML of identical code read 51,498 to 51,503 across builds: Next writes a random
// build ID into it. HTML to 51,520, room for that noise and nothing else (owner, 2026-11-15). The avatar strip's
// arrows centred on the card and faded with the shrink, the filter rail's section names and the item dialog's
// favourite and copy labels centred on their icons: CSS 50,807 over 3 reads, to 51,000 (owner, 2026-11-15). The
// reader kept in place through a resize or a rail drag (JS 522,569), the frame unclipped around the results (CSS
// 50,838) and HTML at 51,506 to 51,508 with live titles: every budget to the next 500 B, so a small change is not
// blocked by a few bytes (owner, 2026-11-15: "提，如果有别的预算紧的也一块提了"). The refresh bar's code back in the
// first load, so a refresh before an idle preload still shows it (JS 524,871 over 3 reads, against 522,819): JS to
// 525,000 (owner, 2026-11-15: "放回首屏加载"). The Ko-fi support link at the end of the filter rail (and in
// Settings > About) with its coffee glyph and dictionary entry: HTML 52,250 B over 3 reads against 51,890 B on HEAD
// with the same dump (JS 523,856 against 523,529, CSS 51,258 unchanged): HTML to 52,500 (owner, 2026-11-25).
// TopNav primary view links (TopNavItem, Badge counts, MobileNav drawer below lg), AppLink (prefetch={false}),
// signed-out favourites sign-in dialog and local-only recent sync prompt: HTML 52,744 B (against 52,142 B on HEAD),
// JS 528,810 B (against 524,343 B on HEAD) and CSS 51,481 B (against 51,463 B on HEAD) over 3 reads on local next
// start with the API: JS to 530,000 and CSS to 52,000 (owner, 2026-11-26: "JS提到530000，CSS提到52000，HTML同意");
// HTML to 53,500 (owner, 2026-11-26: "同意，没问题后提PR"). The unread pages above a start past page 1, read as
// they come near view, in place of the pull for the page above: JS 530,057 B over 3 reads on local next start with
// the API (against 529,838 B on master), after the new code was trimmed and the rebase's filter moved to its lazy
// chunk: JS to the next 500 B, 530,500 (owner, 2026-12-03: "优化不了就提上限").
// Passkey WebAuthn auth and admin step-up (H4): 44 passkey/reauth dictionary strings in the browser dictionary,
// 9 API error code mappings in messages.ts (+126 B), and the /api/admin reauth hook in api.ts (+61 B; zero passkey
// or polyfill code in first load): HTML 55,537 B (against 54,645 B on master a485d13, +892 B), JS 534,032 B (against
// 533,147 B on master, +885 B; size-diff.mjs first-load modules +184 B), CSS 51,846 B (+0 B) over 3 reads on the same
// 300-item database: HTML to 56,000 and JS to 534,500 (owner, 2026-12-07: "A"). Next.js 16.5.1 with Astryx 0.7.20: HTML
// 56,573 B, JS 566,441 B and CSS 58,179 B over 3 reads on the 224,519-item development database, against master's
// 56,041 / 534,075 / 51,846 B on the same host; the Next.js upgrade alone reads 55,673 / 531,314 / 51,846 B, so Astryx
// 0.7.20 is where all of the growth is (the filter rail's preloads: 25,040 to 54,448 B, through the gesture runtime
// the rail's `Switch` imports for its touch drag; first written as `Item.js`'s swipe runtime, corrected 2026-12-11).
// Every budget to the next 500 B: HTML to 57,000, JS to 566,500, CSS to 58,500 (owner, 2026-12-08: "提高预算").
// The rail's two view toggles as `CheckboxInput`s, so its preloads carry no gesture runtime (54,196 to 24,887 B):
// HTML 55,902 B, JS 535,998 B and CSS 58,179 B over 3 reads, against master's 56,434 / 566,127 / 58,179 B on the
// same host and development database (2026-12-11, CPU load 51 to 56 %); the budgets left as they were.
// Astryx 0.7.24, sending only the 176 of 708 library keys the client chunks look up (astryx-keys.json; the whole
// zh catalogue read 60,108 B): HTML 52,197 B, JS 537,112 B and CSS 58,410 B over 3 reads, against master fee38ca's
// 55,974 / 535,997 / 58,179 B on the same host and development database (2026-12-14, CPU load 1 to 9 %; owner
// ruling: "A"); HTML to 53,000 and JS to 538,000, CSS unchanged at 58,500 (owner, 2026-12-14: "53,000 / 538,000 / 58,500").
// Astryx 0.7.29: HTML 33,322 B, JS 538,586 B and CSS 59,955 B against 33,240 / 537,112 / 58,410 B on 15ae2ba
// (3 reads each, same host and local API with 300 synthetic items, CPU load 0 to 6 %). size-diff.mjs attributes
// most of the growth to Astryx core and the neutral theme. Owner chose option A on 2026-12-19: raise JS and CSS only.
// Local Lucide imports and control edge contrast: 34,703 / 538,674 / 59,970 B on the same 300-item fixture
// (3 reads, same host, CPU load 32 to 38 %). No further budget change.
// Astryx 0.7.31, before and after deferring MultiSelector and surface styles and splitting out the failed-image
// mask: 33,922 / 539,542 / 60,483 to 33,852 / 530,452 / 59,992 B. Three lab:size reads per build on one host,
// CPU load 4 to 7 % (2026-12-21). The synthetic catalogue is for comparisons, not a live-title HTML baseline.
// Astryx 0.7.36: 33,851 / 530,454 / 59,992 to 34,223 / 526,815 / 61,296 B. Three lab:size reads per build on one
// host with the official Node 26.15.1 build, CPU load 29 to 49 % (2026-12-28). size-diff.mjs attributes the CSS
// growth to Astryx core and the neutral theme. Without the rules of unused components (astryx-css.mjs), CSS reads
// 50,684 B, and 50,852 B with Homebrew's Node 26.15.1 (3 reads each, same host, CPU load 28 to 36 %): CSS down to
// 51,000, HTML and JS unchanged (owner, 2026-12-28: "做进项目").
const BUDGET = { html: 53_000, js: 539_000, css: 51_000 };

const gz = (buf) => gzipSync(buf, { level: 9 }).length;
const fixture = process.argv.includes("--fixture");
if (fixture && (page.protocol !== "http:" || page.hostname !== "127.0.0.1"))
  throw new Error("Fixture reads require the loopback server");
const get = async (url) => {
  if (fixture && new URL(url).origin !== page.origin)
    throw new Error("External fixture asset");
  const res = await fetch(url, {
    headers: { "accept-encoding": "identity" },
    redirect: fixture ? "error" : "follow",
  });
  if (!res.ok) throw new Error(`${url}: ${res.status}`);
  return Buffer.from(await res.arrayBuffer());
};

const html = await get(page);
const text = html.toString("utf8");
if (fixture && new Set(text.match(/data-item="\d+"/g)).size !== 24) {
  throw new Error("The fixture did not render the first page of 24 items");
}
const refs = (re) => [
  ...new Set([...text.matchAll(re)].map((m) => new URL(m[1], page).href)),
];
// A chunk the page preloads (`<link rel="preload" as="script">`, such as the filter rail's) is fetched with the first
// load as a script tag's is, so it counts too.
const preloads = [...text.matchAll(/<link\b[^>]*>/g)]
  .map((m) => m[0])
  .filter(
    (tag) =>
      /\brel="modulepreload"/.test(tag) ||
      (/\brel="preload"/.test(tag) && /\bas="script"/.test(tag)),
  )
  .map((tag) => tag.match(/\bhref="([^"]+)"/)?.[1])
  .filter(Boolean)
  .map((href) => new URL(href, page).href);
const js = [...new Set([...refs(/<script[^>]+src="([^"]+)"/g), ...preloads])];
const css = refs(/<link[^>]+rel="stylesheet"[^>]+href="([^"]+)"/g);
if (fixture && (!js.length || !css.length))
  throw new Error("Missing fixture assets");
const total = async (urls) =>
  (await Promise.all(urls.map(async (u) => gz(await get(u))))).reduce(
    (a, b) => a + b,
    0,
  );
const rows = {
  html: { files: 1, bytes: gz(html) },
  js: { files: js.length, bytes: await total(js) },
  css: { files: css.length, bytes: await total(css) },
};
for (const [k, r] of Object.entries(rows)) r.budget = BUDGET[k];
console.table(rows);
const over = Object.entries(rows).filter(([, r]) => r.bytes > r.budget);
if (over.length) {
  console.error(`over budget: ${over.map(([k]) => k).join(", ")}`);
  console.error(
    "find what grew with tools/size-diff.mjs (its header says how) before proposing a raise",
  );
  process.exit(1);
}
