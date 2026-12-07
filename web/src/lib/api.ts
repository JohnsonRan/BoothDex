// Same-origin calls to the Rust API (proxied by next.config rewrites).

import type { Refusal } from "./api-types";

export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
    /** why the API refused: version 1's `ProblemCode` (docs/openapi.yaml), which holds every `Refusal`, or an admin
     *  route's `Refusal`; none for an answer that is not the API's */
    public code?: string,
    /** the site key of the check the refusal asks for (`verification_offered`, `verification_required`) */
    public siteKey?: string,
  ) {
    super(message);
  }
}

/**
 * The API errors a catalogue explains in its own words: `codes` by the refusal the API names (crates/api/src/error.rs),
 * `statuses` for the rest by HTTP status.
 */
export type ApiErrors<K extends string> = {
  codes: Readonly<Partial<Record<Refusal, K>>>;
  statuses: Readonly<Partial<Record<number, K>>>;
};

/** The message key for a failed call: what `known` names its error, else `fallback` (a network failure too). */
export function errorKey<K extends string>(
  e: unknown,
  known: ApiErrors<K>,
  fallback: K,
): K {
  if (!(e instanceof ApiError)) return fallback;
  return (
    (e.code && Object.hasOwn(known.codes, e.code)
      ? known.codes[e.code as Refusal]
      : known.statuses[e.status]) ?? fallback
  );
}

/** False while the API is still loading the catalogue (it answers 503) or not reachable at all. */
export const apiReady = () =>
  fetch("/api/health", { cache: "no-store" }).then(
    (r) => r.ok,
    () => false,
  );

/** The check that lifts the stricter rate limits, set by components/verification/pass-host.tsx: true once it passed,
 *  false when the visitor closed it (and before the host is mounted). */
export const passCheck = {
  open: (_siteKey: string) => Promise.resolve(false),
};

/** Step-up re-authentication for `/api/admin/*` writes, set by components/admin/admin-shell.tsx: true once the session
 *  rotated with fresh step-up, false when the admin closed it (and before the console is mounted). */
export const adminReauth = {
  open: () => Promise.resolve(false),
};

/** A server read refused by the stricter limit (lib/server-data.ts): the page offers the check (catalog/refresh.tsx). */
export type PassOffer = { siteKey: string };

type Init = RequestInit & {
  json?: unknown;
  priority?: "high" | "low" | "auto";
};

export function api<T>(path: string, init?: Init): Promise<T> {
  return send<T>(path, init, true);
}

async function send<T>(
  path: string,
  init: Init | undefined,
  offer: boolean,
): Promise<T> {
  const { json, ...rest } = init ?? {};
  const res = await fetch(path, {
    ...rest,
    headers:
      json === undefined
        ? rest.headers
        : { "content-type": "application/json", ...rest.headers },
    body: json === undefined ? rest.body : JSON.stringify(json),
    credentials: "same-origin",
  });
  const body = res.headers.get("content-type")?.includes("json")
    ? await res.json()
    : null;
  if (!res.ok) {
    // the stricter limit of a visitor without a pass (crates/api/src/pass.rs): sent once more after a passed check
    if (
      offer &&
      body?.code === "verification_offered" &&
      (await passCheck.open(body.site_key))
    )
      return send<T>(path, init, false);
    // admin step-up (security review H4): scoped strictly to /api/admin/* and exact code `reauth_required`, retried once
    if (
      offer &&
      path.startsWith("/api/admin/") &&
      res.status === 403 &&
      body?.code === "reauth_required" &&
      (await adminReauth.open())
    )
      return send<T>(path, init, false);
    // version 1 answers a problem (detail, else title); the admin routes their own `error`
    throw new ApiError(
      res.status,
      body?.detail ?? body?.title ?? body?.error ?? res.statusText,
      body?.code,
      body?.site_key,
    );
  }
  return body as T;
}

let accountRequest: Promise<unknown> | null = null;
/** `/api/v1/me`, null signed out; shared by callers asking at the same time (the session and the home page's
 *  avatar both read it on load). */
export function fetchAccount<T>(options?: {
  fresh?: boolean;
}): Promise<T | null> {
  if (options?.fresh) accountRequest = null;
  if (!accountRequest) {
    const p: Promise<unknown> = api<T>("/api/v1/me")
      .catch((e) => {
        if (e instanceof ApiError && e.status === 401) return null;
        throw e;
      })
      .finally(() => {
        if (accountRequest === p) accountRequest = null;
      });
    accountRequest = p;
  }
  return accountRequest as Promise<T | null>;
}
