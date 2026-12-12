// Row-code check: the filter row's MultiSelector (the features clause, catalog/filter/row-multi-selector.tsx) is
// fetched only where the row is shown, and is the same clause wherever it is.
//   1. 1440x900 with the filters at the side (the default): no script carrying MultiSelector is fetched; narrowed to
//      1000 px, the row comes in and its code is fetched.
//   2. 1440x900 with the filters in the row: the clause opens from the keyboard, ArrowDown and Enter pick a feature,
//      and the clause's own clear (x) takes it off again.
//   3. The same with its code held back: a press on the server's trigger opens the clause once the code arrives,
//      with focus on the trigger, so ArrowDown and Enter still pick a feature.
//   node tools/row-code.cjs [page url=http://127.0.0.1:3203/]
const { launch } = require("./lab.cjs");

const [url = "http://127.0.0.1:3203/"] = process.argv.slice(2);
// MultiSelector's own code (its strings also ship in the item dialog's locale catalogue, preloaded when idle)
const MARK = 'displayName="MultiSelector"';
const ROW = encodeURIComponent(JSON.stringify({ filters: "row" }));

let failed = false;
const check = (ok, name, detail) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${name}: ${detail}`);
  if (!ok) failed = true;
};

/** A page whose scripts are read as they arrive: `fetched()` says whether MultiSelector's came, `release()` lets it
 *  through when it is held. */
async function open(browser, { width, filters, hold = false }) {
  const context = await browser.newContext({
    viewport: { width, height: 900 },
    locale: "en-US",
  });
  if (filters)
    await context.addCookies([{ name: "settings", value: filters, url }]);
  let fetched = false;
  let release;
  const held = new Promise((r) => {
    release = r;
  });
  await context.route(/\/_next\/static\/chunks\/.*\.js$/, async (route) => {
    const response = await route.fetch();
    const body = await response.text();
    if (body.includes(MARK)) {
      fetched = true;
      if (hold) await held;
    }
    await route.fulfill({ response, body });
  });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  // a hydration mismatch is only logged (production React: errors #418, #423, #425)
  page.on("console", (m) => {
    if (m.type() === "error" && /hydrat|#41[89]|#42[35]/i.test(m.text()))
      errors.push(m.text().slice(0, 200));
  });
  // a held chunk keeps the network busy: wait for the load event, then for the request (the page has hydrated by then)
  await page.goto(url, { waitUntil: hold ? "load" : "networkidle" });
  if (hold)
    for (let i = 0; i < 100 && !fetched; i++) await page.waitForTimeout(100);
  return { context, page, errors, fetched: () => fetched, release };
}

const clause = (page) =>
  page
    .locator(".filter-clauses")
    .first()
    .getByRole("combobox", { name: "Features" });
const featureParam = (page) =>
  new URL(page.url()).searchParams.getAll("feature");
const pick = async (page) => {
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await page.waitForURL(/feature=/, { timeout: 5000 }).catch(() => {});
  return featureParam(page);
};

(async () => {
  const browser = await launch();

  // 1
  {
    const t = await open(browser, { width: 1440 });
    await t.page.waitForTimeout(1500);
    check(
      !t.fetched(),
      "beside the rail, MultiSelector is not fetched",
      t.fetched() ? "fetched" : "not fetched",
    );
    await t.page.setViewportSize({ width: 1000, height: 900 });
    await t.page.waitForTimeout(1500);
    check(
      t.fetched(),
      "narrowed to 1000 px, it is fetched",
      t.fetched() ? "fetched" : "not fetched",
    );
    check(!t.errors.length, "no page errors", t.errors.join(" | ") || "none");
    await t.context.close();
  }

  // 2
  {
    const t = await open(browser, { width: 1440, filters: ROW });
    check(
      t.fetched(),
      "with the filters in the row, it is fetched",
      t.fetched() ? "fetched" : "not fetched",
    );
    const trigger = clause(t.page);
    await trigger.focus();
    await t.page.keyboard.press("ArrowDown");
    await t.page.getByRole("listbox").waitFor({ timeout: 3000 });
    const picked = await pick(t.page);
    check(
      picked.length === 1,
      "ArrowDown and Enter pick a feature",
      `feature=${picked.join(",")}`,
    );
    await t.page.keyboard.press("Escape");
    // the clause's own clear, inside its field: not the readout's "Clear all"
    const field = trigger.locator(
      "xpath=ancestor::*[contains(@class,'astryx-field')][1]",
    );
    const clear = field.getByRole("button", { name: /^Clear/ });
    const clears = await clear.count();
    if (clears) {
      await clear.first().click();
      await t.page.waitForTimeout(1500);
    }
    check(
      clears === 1 && !featureParam(t.page).length,
      "its clear (x) takes the feature off",
      `${clears} clear button(s), feature=${featureParam(t.page).join(",")}`,
    );
    check(!t.errors.length, "no page errors", t.errors.join(" | ") || "none");
    await t.context.close();
  }

  // 3
  {
    const t = await open(browser, { width: 1440, filters: ROW, hold: true });
    await clause(t.page).click();
    const early = await t.page.getByRole("listbox").count();
    t.release();
    await t.page
      .getByRole("listbox")
      .waitFor({ timeout: 5000 })
      .catch(() => {});
    const opened = await t.page.getByRole("listbox").count();
    const focus = await t.page.evaluate(() => {
      const a = document.activeElement;
      return `${a?.getAttribute("role")} "${a?.textContent?.trim()}"`;
    });
    check(
      !early && opened === 1,
      "a press before the code opens the clause when it arrives",
      `before ${early}, after ${opened}`,
    );
    check(
      focus.startsWith("combobox"),
      "focus is on the clause's trigger",
      focus,
    );
    const picked = await pick(t.page);
    check(
      picked.length === 1,
      "ArrowDown and Enter then pick a feature",
      `feature=${picked.join(",")}`,
    );
    check(!t.errors.length, "no page errors", t.errors.join(" | ") || "none");
    await t.context.close();
  }

  await browser.close();
  console.log(failed ? "row-code: FAIL" : "row-code: ok");
  process.exit(failed ? 1 : 0);
})();
