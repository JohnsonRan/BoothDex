// Row-code check: the filter row's MultiSelector (the features clause, catalog/filter/row-multi-selector.tsx) is
// fetched only where the row is shown, is the same clause wherever it is, and keeps what the visitor does before
// its code arrives.
//   1. 1440x900 with the filters at the side (the default): no script carrying MultiSelector is fetched; narrowed to
//      1000 px, the row comes in and its code is fetched.
//   2. 1440x900 with the filters in the row: ArrowDown and Enter pick a feature, and the clause's clear (x) takes it
//      off again.
//   With MultiSelector's code held back, then let through:
//   3. a press on the server's trigger opens the clause when the code arrives, with focus on its trigger;
//   4. ArrowDown, ArrowDown, Enter typed on it pick the same feature as on a loaded clause, and "v" opens the list on
//      VRCFury (type-ahead);
//   5. a press followed by Escape, or by Tab to the next control, leaves the clause closed;
//   6. the clear (x) of a set clause takes the feature off at once;
//   7. at 390x844 the "+N" sheet shows the clause as a busy button, and MultiSelector's once it arrives;
//   8. with the fetch failing, the clause becomes a button that loads it again and opens it, pressed or by Enter.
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

/** A page whose scripts are read as they arrive. `fetched()` says whether MultiSelector's came; with `hold` it waits
 *  for `release()`; with `fail` it is refused until `heal()`. */
async function open(
  browser,
  {
    width,
    height = 900,
    filters,
    path = "",
    hold = false,
    fail = false,
    mobile = false,
  },
) {
  const context = await browser.newContext({
    viewport: { width, height },
    locale: "en-US",
    isMobile: mobile,
    hasTouch: mobile,
  });
  if (filters)
    await context.addCookies([{ name: "settings", value: filters, url }]);
  let fetched = false;
  let failing = fail;
  let release;
  const held = new Promise((r) => {
    release = r;
  });
  await context.route(/\/_next\/static\/chunks\/.*\.js$/, async (route) => {
    const response = await route.fetch();
    const body = await response.text();
    if (body.includes(MARK)) {
      fetched = true;
      if (failing) return route.abort("failed");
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
  await page.goto(url + path, {
    waitUntil: hold || fail ? "load" : "networkidle",
  });
  if (hold || fail)
    for (let i = 0; i < 100 && !fetched; i++) await page.waitForTimeout(100);
  await page.waitForTimeout(300);
  return {
    context,
    page,
    errors,
    fetched: () => fetched,
    release,
    heal: () => {
      failing = false;
    },
  };
}

const clause = (page) =>
  page
    .locator(".filter-clauses")
    .first()
    .getByRole("combobox", { name: "Features" });
const standIn = (scope) => scope.getByRole("button", { name: /^Features/ });
const listOpen = (page) =>
  page.getByRole("listbox").filter({ visible: true }).count();
const featureParam = (page) =>
  new URL(page.url()).searchParams.getAll("feature");
const settle = async (page) => {
  await page.waitForTimeout(1200);
  return featureParam(page);
};
const focused = (page) =>
  page.evaluate(() => {
    const a = document.activeElement;
    return `${a?.getAttribute("role") ?? a?.tagName} "${a?.textContent?.trim().slice(0, 20)}"`;
  });
const noErrors = (t) =>
  check(!t.errors.length, "no page errors", t.errors.join(" | ") || "none");

(async () => {
  const browser = await launch();

  // 1
  {
    const t = await open(browser, { width: 1440 });
    await t.page.waitForTimeout(1200);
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
    noErrors(t);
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
    await clause(t.page).focus();
    await t.page.keyboard.press("ArrowDown");
    await t.page.getByRole("listbox").waitFor({ timeout: 3000 });
    await t.page.keyboard.press("ArrowDown");
    await t.page.keyboard.press("Enter");
    const picked = await settle(t.page);
    check(
      picked.join() === "ma",
      "ArrowDown, ArrowDown, Enter pick MA",
      `feature=${picked.join(",")}`,
    );
    await t.page.keyboard.press("Escape");
    const clear = t.page
      .locator(".filter-clauses")
      .first()
      .getByRole("button", { name: /^Clear all/ });
    const clears = await clear.count();
    if (clears) await clear.first().click();
    const after = await settle(t.page);
    check(
      clears === 1 && !after.length,
      "its clear (x) takes the feature off",
      `${clears} clear button(s), feature=${after.join(",")}`,
    );
    noErrors(t);
    await t.context.close();
  }

  // 3
  {
    const t = await open(browser, { width: 1440, filters: ROW, hold: true });
    await clause(t.page).click();
    const early = await listOpen(t.page);
    t.release();
    await t.page
      .getByRole("listbox")
      .waitFor({ timeout: 5000 })
      .catch(() => {});
    check(
      !early && (await listOpen(t.page)) === 1,
      "a press before the code opens the clause when it arrives",
      `before ${early}, after ${await listOpen(t.page)}`,
    );
    const focus = await focused(t.page);
    check(
      focus.startsWith("combobox"),
      "focus is on the clause's trigger",
      focus,
    );
    noErrors(t);
    await t.context.close();
  }

  // 4
  for (const [name, keys, want] of [
    ["ArrowDown, ArrowDown, Enter", ["ArrowDown", "ArrowDown", "Enter"], "ma"],
    ['"v", then Enter', ["v", "Enter"], "vrcfury"],
  ]) {
    const t = await open(browser, { width: 1440, filters: ROW, hold: true });
    await clause(t.page).focus();
    for (const k of keys) await t.page.keyboard.press(k);
    const early = featureParam(t.page);
    t.release();
    const picked = await settle(t.page);
    check(
      !early.length && picked.join() === want,
      `${name} typed before the code pick ${want}`,
      `before ${early.join(",") || "-"}, after ${picked.join(",") || "-"}`,
    );
    noErrors(t);
    await t.context.close();
  }

  // 5
  for (const [name, key] of [
    ["Escape", "Escape"],
    ["Tab away", "Tab"],
  ]) {
    const t = await open(browser, { width: 1440, filters: ROW, hold: true });
    await clause(t.page).click();
    await t.page.keyboard.press(key);
    t.release();
    await t.page.waitForTimeout(1500);
    const opened = await listOpen(t.page);
    const focus = await focused(t.page);
    check(
      !opened && (key === "Escape" || !focus.startsWith("combobox")),
      `a press then ${name} before the code leaves it closed`,
      `list ${opened}, focus ${focus}`,
    );
    noErrors(t);
    await t.context.close();
  }

  // 6
  {
    const t = await open(browser, {
      width: 1440,
      filters: ROW,
      path: "?feature=quest",
      hold: true,
    });
    await t.page
      .locator(".filter-clauses")
      .first()
      .getByRole("button", { name: /^Clear all/ })
      .click();
    const early = await settle(t.page);
    t.release();
    await t.page.waitForTimeout(1200);
    const text = (await clause(t.page).textContent())?.trim();
    check(
      !early.length && text === "Features",
      "the clear (x) before the code takes the feature off at once",
      `feature=${early.join(",") || "-"} before the code; trigger after: "${text}"`,
    );
    noErrors(t);
    await t.context.close();
  }

  // 7
  {
    const t = await open(browser, {
      width: 390,
      height: 844,
      mobile: true,
      hold: true,
    });
    await t.page
      .locator(".filter-row button")
      // OverflowList's measuring copy holds a hidden one first
      .filter({ hasText: /^\+\d+$/, visible: true })
      .first()
      .click();
    const sheet = t.page.getByRole("dialog");
    await sheet.waitFor({ timeout: 5000 });
    const busy = await standIn(sheet)
      .first()
      .getAttribute("aria-busy")
      .catch(() => null);
    const shown = await standIn(sheet).count();
    t.release();
    await sheet
      .getByRole("combobox", { name: "Features" })
      .waitFor({ timeout: 5000 })
      .catch(() => {});
    const real = await sheet
      .getByRole("combobox", { name: "Features" })
      .count();
    check(
      shown === 1 && busy === "true" && real === 1,
      'the "+N" sheet shows a busy stand-in, then the clause',
      `stand-in ${shown} (aria-busy ${busy}), clause after ${real}`,
    );
    noErrors(t);
    await t.context.close();
  }

  // 8
  for (const how of ["a press", "Enter"]) {
    const t = await open(browser, { width: 1440, filters: ROW, fail: true });
    const scope = t.page.locator(".filter-clauses").first();
    const button = standIn(scope);
    // the fetch started at hydration fails as well before the button shows
    await button
      .first()
      .waitFor({ timeout: 10000 })
      .catch(() => {});
    const shown = await button.count();
    const busy = shown ? await button.first().getAttribute("aria-busy") : null;
    if (shown && how === "Enter") {
      // focused while the fetch still fails, so the retry starts with the key
      await button.first().focus();
      await t.page.waitForTimeout(500);
      t.heal();
      await t.page.keyboard.press("Enter");
    } else {
      t.heal();
      if (shown) await button.first().click();
    }
    await t.page
      .getByRole("listbox")
      .waitFor({ timeout: 5000 })
      .catch(() => {});
    check(
      shown === 1 && busy !== "true" && (await listOpen(t.page)) === 1,
      `a failed fetch leaves a button that ${how} loads and opens`,
      `stand-in ${shown} (aria-busy ${busy}), list ${await listOpen(t.page)}`,
    );
    await t.context.close();
  }

  await browser.close();
  console.log(failed ? "row-code: FAIL" : "row-code: ok");
  process.exit(failed ? 1 : 0);
})();
