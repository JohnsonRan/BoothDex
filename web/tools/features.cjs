// Cold feature picker, in the wide filter row and the phone's overflow sheet. Use the same
// local production server and Playwright setup as tools/nav.cjs. No search provider needed.
const assert = require("node:assert/strict");
const { launch } = require("./lab.cjs");

async function exercise(browser, origin, phone) {
  const page = await browser.newPage({
    viewport: { width: phone ? 390 : 1920, height: 900 },
    hasTouch: phone,
  });
  page.setDefaultTimeout(5000);
  await page.context().addCookies([
    {
      url: origin,
      name: "settings",
      value: encodeURIComponent(JSON.stringify({ filters: "row", ui: "zh" })),
    },
  ]);
  await page.goto(origin);
  await page.locator("[data-item]").first().waitFor();
  if (phone) await page.getByRole("button", { name: /另外.*筛选/ }).tap();
  const trigger = page.getByRole("combobox", { name: "功能", exact: true });
  const list = page.getByRole("listbox", { name: "功能" });
  const selected = (name) =>
    page.waitForURL((url) => url.searchParams.getAll("feature").includes(name));
  if (phone) {
    await trigger.tap();
    await list.getByRole("option", { name: /^Quest/ }).tap();
  } else {
    await trigger.press("ArrowDown");
    await list.waitFor();
    await page.keyboard.press("Enter");
  }
  await selected("quest");
  await list.getByRole("option", { name: /^MA/ }).click();
  await selected("ma");
  assert.deepEqual(new URL(page.url()).searchParams.getAll("feature").sort(), [
    "ma",
    "quest",
  ]);
  await page.keyboard.press("Escape");
  await list.waitFor({ state: "hidden" });
  await page.getByRole("button", { name: /^清除.*功能$/ }).click();
  await page.waitForURL((url) => !url.searchParams.has("feature"));
  await page.close();
}

(async () => {
  const browser = await launch();
  try {
    const origin = process.argv[2] ?? "http://127.0.0.1:3100/";
    await exercise(browser, origin, false);
    await exercise(browser, origin, true);
    console.log(
      "Feature picker: keyboard, touch, multi-selection and clear passed",
    );
  } finally {
    await browser.close();
  }
})();
