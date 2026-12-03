import { expect, test } from "bun:test";
import { NextRequest } from "next/server";
import { config, proxy } from "./proxy";

// NextResponse.next({ request: { headers } }) hands the request's new headers on as these
const passed = (response: Response, name: string) =>
  response.headers.get(`x-middleware-request-${name}`);

test("the API gets every query string as sent, a list's literal + included", () => {
  // the API's requests and the home page; nothing else is held up
  expect(config.matcher).toEqual(["/", "/api/:path*"]);

  const search = "?avatars=shinano+kipfel&btags=3D%20Model&q=C%2B%2B";
  const response = proxy(
    new NextRequest(`http://site/api/search${search}`, {
      // a header the browser made up is replaced
      headers: { "x-raw-query": "?avatars=other" },
    }),
  );
  expect(passed(response, "x-raw-query")).toBe(search);
  expect(
    passed(proxy(new NextRequest("http://site/api/categories")), "x-raw-query"),
  ).toBe("");
});
