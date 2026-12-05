// Hands the home page its query string as sent, in a header (RAW_QUERY_HEADER). A link from before API version 1
// separates a list's values by a literal "+" and writes a "+" inside a value as "%2B" (lib/old-link.ts), so only the
// raw string tells the avatars "shinano" and "kipfel" from one value "shinano+kipfel": Next gives a page decoded
// `searchParams`, where a literal "+" and an encoded space both read as a space. It is set on every request to the
// home page, so a header the browser sent never reaches it.
import { type NextRequest, NextResponse } from "next/server";
import { RAW_QUERY_HEADER } from "@/lib/catalog";

export function proxy(request: NextRequest) {
  const headers = new Headers(request.headers);
  headers.set(RAW_QUERY_HEADER, request.nextUrl.search);
  return NextResponse.next({ request: { headers } });
}

export const config = { matcher: ["/"] };
