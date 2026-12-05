// Hands on each request's query string as sent, in a header (RAW_QUERY_HEADER). A link from before API version 1
// separates a list's values by a literal "+" and writes a "+" inside a value as "%2B" (lib/old-link.ts), so only the
// raw string tells the avatars "shinano" and "kipfel" from one value "shinano+kipfel".
// - The home page reads it: Next gives a page decoded `searchParams`, where a literal "+" and an encoded space both
//   read as a space.
// - /api passes it on to the old API (crates/api/src/raw_query.rs): the next.config rewrite decodes the query as a form
//   and encodes it again, so every "+" the browser sent arrived as "%20" and a list as one value. It is set on every
//   request the rewrite forwards (next.config.ts routes are case-sensitive, as the matcher is), so a header the
//   browser sent never reaches the API.
import { type NextRequest, NextResponse } from "next/server";
import { RAW_QUERY_HEADER } from "@/lib/catalog";

export function proxy(request: NextRequest) {
  const headers = new Headers(request.headers);
  headers.set(RAW_QUERY_HEADER, request.nextUrl.search);
  return NextResponse.next({ request: { headers } });
}

export const config = { matcher: ["/", "/api/:path*"] };
