import { expect, test } from "bun:test";
import nextConfig, { shareImageHash } from "./next.config";
import { config as proxyConfig } from "./src/proxy";

/** The one policy every path is sent, as each directive's name to its sources. */
const policy = async () => {
  const rules = (await nextConfig.headers?.()) ?? [];
  const csp = rules.flatMap((rule) =>
    rule.headers
      .filter((h) => h.key.toLowerCase() === "content-security-policy")
      .map((h) => ({ rule, value: h.value })),
  );
  // one unconditional rule for every path: a second rule or a condition could send another policy somewhere
  expect(csp.length).toBe(1);
  const [{ rule, value }] = csp;
  expect(rule.source).toBe("/(.*)");
  expect(rule.has).toBeUndefined();
  expect(rule.missing).toBeUndefined();
  return new Map(
    value.split(";").map((directive) => {
      const [name, ...sources] = directive.trim().split(/\s+/);
      return [name, sources];
    }),
  );
};

test("every path is sent one policy that allows images from this origin and data: only", async () => {
  const imgSrc = (await policy()).get("img-src");
  expect(imgSrc?.length).toBeGreaterThan(0);
  for (const source of imgSrc ?? [])
    expect(["'self'", "data:"]).toContain(source);
});

test("the policy refuses plugin content, any <base> element and framing by any page", async () => {
  const csp = await policy();
  expect(csp.get("object-src")).toEqual(["'none'"]);
  expect(csp.get("base-uri")).toEqual(["'none'"]);
  expect(csp.get("frame-ancestors")).toEqual(["'none'"]);
});

test("every path sends the companion security and privacy headers", async () => {
  const rules = (await nextConfig.headers?.()) ?? [];
  const match = rules.find(
    (r) =>
      r.source === "/(.*)" &&
      r.has === undefined &&
      r.missing === undefined &&
      r.headers.some((h) => h.key.toLowerCase() === "x-content-type-options"),
  );
  expect(match).toBeDefined();
  const map = new Map(
    (match?.headers ?? []).map((h) => [h.key.toLowerCase(), h.value]),
  );
  expect(map.get("x-content-type-options")).toBe("nosniff");
  expect(map.get("referrer-policy")).toBe("strict-origin-when-cross-origin");
  expect(map.get("permissions-policy")).toBe(
    "camera=(), geolocation=(), microphone=()",
  );
  expect(map.get("x-frame-options")).toBe("DENY");
  expect(map.get("cross-origin-opener-policy")).toBe(
    "same-origin-allow-popups",
  );
});

test("the share image hash changes with each font and renderer file that draws /og.png", () => {
  const base = shareImageHash((path) => path);
  for (const changed of [
    "node_modules/@fontsource/figtree/files/figtree-latin-500-normal.woff",
    "node_modules/@fontsource/figtree/files/figtree-latin-700-normal.woff",
    "node_modules/next/dist/compiled/@vercel/og/index.node.js",
    "node_modules/next/dist/compiled/@vercel/og/resvg.wasm",
    "node_modules/sharp/package.json",
  ])
    expect(
      shareImageHash((path) => (path === changed ? `${path} v2` : path)),
    ).not.toBe(base);
});

test("every path forwarded to the API passes through proxy.ts, in any letter case", async () => {
  const rewrites = await nextConfig.rewrites?.();
  const list = Array.isArray(rewrites) ? rewrites : [];
  const toApi = list.filter((r) => r.destination.includes("/api/"));
  expect(toApi.length).toBeGreaterThan(0);
  // the matcher sets x-raw-query on these paths; a rewrite that also matched "/API/..." would skip it
  for (const r of toApi) expect(proxyConfig.matcher).toContain(r.source);
  expect(nextConfig.experimental?.caseSensitiveRoutes).toBe(true);
});
