import { expect, test } from "bun:test";
import {
  ApiError,
  type ApiErrors,
  adminReauth,
  api,
  errorKey,
  fetchAccount,
  passCheck,
} from "./api";

test("fetchAccount shares startup requests, allows fresh bypass and starts anew once settled", async () => {
  const originalFetch = globalThis.fetch;
  let calls = 0;
  type Deferred = {
    resolve: (res: Response) => void;
    reject: (err: unknown) => void;
  };
  const deferreds: Deferred[] = [];

  globalThis.fetch = (async (
    _input: RequestInfo | URL,
    _init?: RequestInit,
  ) => {
    calls++;
    return new Promise<Response>((resolve, reject) => {
      deferreds.push({ resolve, reject });
    });
  }) as typeof fetch;

  try {
    // (a) two plain calls share one request
    const p1 = fetchAccount<{ id: number }>();
    const p2 = fetchAccount<{ id: number }>();
    expect(calls).toBe(1);
    expect(deferreds).toHaveLength(1);

    // (b) a fresh call while a request is pending starts a new request and gets the new response
    const pFresh = fetchAccount<{ id: number }>({ fresh: true });
    expect(calls).toBe(2);
    expect(deferreds).toHaveLength(2);

    deferreds[0].resolve(
      new Response(JSON.stringify({ id: 1 }), {
        status: 200,
        headers: { "content-type": "application/json" },
      }),
    );
    deferreds[1].resolve(
      new Response(JSON.stringify({ id: 2 }), {
        status: 200,
        headers: { "content-type": "application/json" },
      }),
    );

    const [r1, r2, rFresh] = await Promise.all([p1, p2, pFresh]);
    expect(r1).toEqual({ id: 1 });
    expect(r2).toEqual({ id: 1 });
    expect(rFresh).toEqual({ id: 2 });

    // (c) after a request settles, the next plain call starts a new request
    const p3 = fetchAccount<{ id: number }>();
    expect(calls).toBe(3);
    expect(deferreds).toHaveLength(3);

    deferreds[2].resolve(
      new Response(JSON.stringify({ id: 3 }), {
        status: 200,
        headers: { "content-type": "application/json" },
      }),
    );
    const r3 = await p3;
    expect(r3).toEqual({ id: 3 });
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("superseded request settling does not clear newer pending fresh request", async () => {
  const originalFetch = globalThis.fetch;
  let calls = 0;
  type Deferred = {
    resolve: (res: Response) => void;
    reject: (err: unknown) => void;
  };
  const deferreds: Deferred[] = [];

  globalThis.fetch = (async (
    _input: RequestInfo | URL,
    _init?: RequestInit,
  ) => {
    calls++;
    return new Promise<Response>((resolve, reject) => {
      deferreds.push({ resolve, reject });
    });
  }) as typeof fetch;

  try {
    // start A
    const pA = fetchAccount<{ id: number }>();
    expect(calls).toBe(1);

    // start fresh B
    const pB = fetchAccount<{ id: number }>({ fresh: true });
    expect(calls).toBe(2);

    // settle A first
    deferreds[0].resolve(
      new Response(JSON.stringify({ id: 1 }), {
        status: 200,
        headers: { "content-type": "application/json" },
      }),
    );
    const rA = await pA;
    expect(rA).toEqual({ id: 1 });

    // a plain call while B is pending must share B (fetch called exactly twice)
    const pC = fetchAccount<{ id: number }>();
    expect(calls).toBe(2);

    // settle B
    deferreds[1].resolve(
      new Response(JSON.stringify({ id: 2 }), {
        status: 200,
        headers: { "content-type": "application/json" },
      }),
    );
    const [rB, rC] = await Promise.all([pB, pC]);
    expect(rB).toEqual({ id: 2 });
    expect(rC).toEqual({ id: 2 });
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("a failed call's message key: the refusal's code, else its status, else the fallback", () => {
  const known: ApiErrors<string> = {
    codes: { saved_search_limit: "saved.limit" },
    statuses: { 401: "error.signIn" },
  };
  const key = (e: unknown) => errorKey(e, known, "error.failed");
  expect(key(new ApiError(409, "reworded", "saved_search_limit"))).toBe(
    "saved.limit",
  );
  // an API that names no code yet, and a refusal this catalogue does not word
  expect(key(new ApiError(409, "Saved search limit reached."))).toBe(
    "error.failed",
  );
  expect(key(new ApiError(401, "Sign in required", "sign_in_required"))).toBe(
    "error.signIn",
  );
  // a code is never looked up on the prototype
  expect(key(new ApiError(500, "x", "constructor" as never))).toBe(
    "error.failed",
  );
  expect(key(new TypeError("Failed to fetch"))).toBe("error.failed");
});

test("a refused call throws the problem's status, code and detail, else its title; an admin refusal its error", async () => {
  const originalFetch = globalThis.fetch;
  let answer: Response = new Response();
  globalThis.fetch = (async () => answer) as unknown as typeof fetch;
  const problem = (body: object, status: number) =>
    new Response(JSON.stringify(body), {
      status,
      headers: { "content-type": "application/problem+json" },
    });
  const refusal = async (path: string) => {
    const e: unknown = await api(path).catch((e) => e);
    expect(e).toBeInstanceOf(ApiError);
    const { status, code, message } = e as ApiError;
    return [status, code, message];
  };
  try {
    answer = problem(
      {
        type: "https://boothdex.dev/problems/name_taken",
        title: "Username or email is already taken.",
        status: 409,
        code: "name_taken",
      },
      409,
    );
    expect(await refusal("/api/v1/auth/register")).toEqual([
      409,
      "name_taken",
      "Username or email is already taken.",
    ]);
    answer = problem(
      {
        type: "https://boothdex.dev/problems/bad_request",
        title: "Bad request.",
        status: 400,
        code: "bad_request",
        detail: "At most 50 avatars, each once.",
      },
      400,
    );
    expect(await refusal("/api/v1/me/avatars")).toEqual([
      400,
      "bad_request",
      "At most 50 avatars, each once.",
    ]);
    answer = Response.json(
      { ok: false, code: "no_such_job", error: "No such job." },
      { status: 404 },
    );
    expect(await refusal("/api/admin/jobs/9")).toEqual([
      404,
      "no_such_job",
      "No such job.",
    ]);
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("fetchAccount reads a signed-out visitor's 401 as no account, and throws other failures", async () => {
  const originalFetch = globalThis.fetch;
  let asked = "";
  let status = 401;
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    asked = String(input);
    return new Response(
      JSON.stringify({ status, code: "sign_in_required", title: "Sign in." }),
      { status, headers: { "content-type": "application/problem+json" } },
    );
  }) as unknown as typeof fetch;
  try {
    expect(await fetchAccount({ fresh: true })).toBeNull();
    expect(asked).toBe("/api/v1/me");
    status = 500;
    const e = await fetchAccount({ fresh: true }).catch((e) => e);
    expect(e).toBeInstanceOf(ApiError);
    expect((e as ApiError).status).toBe(500);
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("a 429 that offers the check opens it, and a passed check sends the request once more", async () => {
  const originalFetch = globalThis.fetch;
  const originalOpen = passCheck.open;
  const offered = () =>
    Response.json(
      {
        status: 429,
        code: "verification_offered",
        title: "Too many requests. Try again shortly.",
        site_key: "0x-site",
      },
      { status: 429, headers: { "retry-after": "1" } },
    );
  const plain = () =>
    Response.json(
      {
        status: 429,
        code: "rate_limited",
        title: "Too many requests. Try again shortly.",
      },
      { status: 429 },
    );
  let answers: (() => Response)[] = [];
  let sent = 0;
  let asked: string[] = [];
  let passes = true;
  globalThis.fetch = (async () => {
    sent++;
    return (answers.shift() ?? (() => Response.json({ items: [] })))();
  }) as unknown as typeof fetch;
  passCheck.open = async (siteKey) => {
    asked.push(siteKey);
    return passes;
  };
  const refusal = async () => {
    const e = (await api("/api/v1/items").catch((e) => e)) as ApiError;
    return [e.status, e.code];
  };
  const reset = (next: (() => Response)[], pass: boolean) => {
    [sent, asked, answers, passes] = [0, [], next, pass];
  };
  try {
    // passed: the request goes again and its answer is the call's
    reset([offered], true);
    expect(await api("/api/v1/items")).toEqual({ items: [] });
    expect([sent, asked]).toEqual([2, ["0x-site"]]);

    // refused again after a pass: no second check, the refusal is thrown
    reset([offered, offered], true);
    expect(await refusal()).toEqual([429, "verification_offered"]);
    expect([sent, asked.length]).toEqual([2, 1]);

    // closed: thrown as it came, nothing sent again
    reset([offered], false);
    expect(await refusal()).toEqual([429, "verification_offered"]);
    expect([sent, asked.length]).toEqual([1, 1]);

    // a plain 429 never offers the check
    reset([plain], true);
    expect(await refusal()).toEqual([429, "rate_limited"]);
    expect([sent, asked.length]).toEqual([1, 0]);
  } finally {
    globalThis.fetch = originalFetch;
    passCheck.open = originalOpen;
  }
});

test("fetch priority is forwarded when supplied", async () => {
  const originalFetch = globalThis.fetch;
  let seenPriority: string | undefined;
  globalThis.fetch = (async (_input: RequestInfo | URL, init?: RequestInit) => {
    seenPriority = (init as { priority?: string } | undefined)?.priority;
    return Response.json({});
  }) as unknown as typeof fetch;
  try {
    await api("/api/v1/me/views", {
      method: "POST",
      json: { views: [] },
      priority: "low",
    });
    expect(seenPriority).toBe("low");
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test("an /api/admin 403 reauth_required opens step-up once and retries, while non-admin routes never do", async () => {
  const originalFetch = globalThis.fetch;
  const originalOpen = adminReauth.open;
  const reauthRequired = () =>
    Response.json(
      { ok: false, code: "reauth_required", error: "Re-authenticate." },
      { status: 403 },
    );
  const forbidden = () =>
    Response.json(
      { ok: false, code: "forbidden", error: "Forbidden." },
      { status: 403 },
    );
  let answers: (() => Response)[] = [];
  let sent = 0;
  let prompted = 0;
  let passes = true;
  globalThis.fetch = (async () => {
    sent++;
    return (answers.shift() ?? (() => Response.json({ ok: true })))();
  }) as unknown as typeof fetch;
  adminReauth.open = async () => {
    prompted++;
    return passes;
  };
  const reset = (next: (() => Response)[], pass: boolean) => {
    [sent, prompted, answers, passes] = [0, 0, next, pass];
  };
  try {
    // admin route + reauth_required -> prompt once and retry
    reset([reauthRequired], true);
    expect(await api("/api/admin/jobs", { method: "POST", json: {} })).toEqual({
      ok: true,
    });
    expect([sent, prompted]).toEqual([2, 1]);

    // second 403 reauth_required does not loop
    reset([reauthRequired, reauthRequired], true);
    const second = (await api("/api/admin/jobs", { method: "POST" }).catch(
      (e) => e,
    )) as ApiError;
    expect([second.status, second.code, sent, prompted]).toEqual([
      403,
      "reauth_required",
      2,
      1,
    ]);

    // cancelled step-up rethrows without retry
    reset([reauthRequired], false);
    const cancelled = (await api("/api/admin/jobs", { method: "POST" }).catch(
      (e) => e,
    )) as ApiError;
    expect([cancelled.status, cancelled.code, sent, prompted]).toEqual([
      403,
      "reauth_required",
      1,
      1,
    ]);

    // other 403 codes on /api/admin never open step-up
    reset([forbidden], true);
    const other = (await api("/api/admin/users/1/reset", {
      method: "POST",
    }).catch((e) => e)) as ApiError;
    expect([other.status, other.code, sent, prompted]).toEqual([
      403,
      "forbidden",
      1,
      0,
    ]);

    // non-admin routes (e.g. Settings passkey delete) never use adminReauth
    reset([reauthRequired], true);
    const nonAdmin = (await api("/api/v1/me/passkeys/1", {
      method: "DELETE",
    }).catch((e) => e)) as ApiError;
    expect([nonAdmin.status, nonAdmin.code, sent, prompted]).toEqual([
      403,
      "reauth_required",
      1,
      0,
    ]);
  } finally {
    globalThis.fetch = originalFetch;
    adminReauth.open = originalOpen;
  }
});
