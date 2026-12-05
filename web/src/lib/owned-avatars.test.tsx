import { afterEach, expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import {
  accountOwned,
  clearOwned,
  ownedFilter,
  ownedNow,
  picksOwned,
  refreshOwned,
  saveOwned,
  setOwnedAccount,
  useOwnedAvatars,
  useOwnedAvatarsRead,
} from "./owned-avatars";

const owned = [
  { slug: "shinano", en: "Shinano" },
  { slug: "kipfel", en: "Kipfel" },
];

test("picksOwned matches the owned avatars in any order and nothing else", () => {
  expect(ownedFilter(owned)).toBe("shinano+kipfel");
  expect(picksOwned("kipfel+shinano", owned)).toBe(true);
  expect(picksOwned("shinano", owned)).toBe(false);
  expect(picksOwned("shinano+kipfel+manuka", owned)).toBe(false);
  expect(picksOwned("", [])).toBe(false);
  // one owned avatar is picked by its own card
  expect(picksOwned("shinano", owned.slice(0, 1))).toBe(false);
});

/** What the server render reads of the owned avatars. */
function Probe() {
  return `${useOwnedAvatarsRead() === undefined}:${useOwnedAvatars().length}`;
}

test("the server render has read no owned avatars, and shows none", () => {
  expect(renderToStaticMarkup(<Probe />)).toBe("true:0");
});

// This browser's storage and the account's /api/v1/me/avatars, for the sync below.
const store = new Map<string, string>();
globalThis.localStorage = {
  getItem: (k: string) => store.get(k) ?? null,
  setItem: (k: string, v: string) => store.set(k, v),
  removeItem: (k: string) => store.delete(k),
} as unknown as Storage;
globalThis.document ??= {
  documentElement: { dataset: {} },
} as unknown as Document;

const av = (slug: string) => ({
  slug,
  en: slug,
  ja: null,
  ko: null,
  image_url: null,
});
const slugs = (list: { slug: string }[] | null | undefined) =>
  list?.map((a) => a.slug);

/** An account holding `held`; `refuse` fails its writes, `down` its reads. Records each write's slugs. */
function account(
  held: string[],
  opts: { refuse?: boolean; down?: boolean } = {},
) {
  const writes: string[][] = [];
  globalThis.fetch = (async (path: string, init?: RequestInit) => {
    expect(path).toBe("/api/v1/me/avatars");
    if (init?.method === "PUT") {
      if (opts.refuse) return Response.json({ status: 400 }, { status: 400 });
      const sent = JSON.parse(String(init.body)).slugs as string[];
      writes.push(sent);
      held = sent;
    } else if (opts.down)
      return Response.json({ status: 500 }, { status: 500 });
    return Response.json({ items: held.map(av) });
  }) as unknown as typeof fetch;
  return writes;
}

/** A signed-out visitor's list, kept in this browser. */
const keepLocal = (list: string[]) => saveOwned(list.map(av));

const realFetch = globalThis.fetch;
afterEach(() => {
  globalThis.fetch = realFetch;
  clearOwned();
  setOwnedAccount(null);
  store.clear();
});

test("at sign-in this browser's new avatars join the account's after its own, written back once, then leave the browser", async () => {
  await keepLocal(["kipfel", "shinano", "manuka"]);
  const writes = account(["shinano", "rusk"]);
  expect(slugs(await accountOwned())).toEqual([
    "shinano",
    "rusk",
    "kipfel",
    "manuka",
  ]);
  expect(writes).toEqual([["shinano", "rusk", "kipfel", "manuka"]]);
  expect(store.has("ownedAvatars")).toBe(false);
});

test("at sign-in nothing is written when this browser adds nothing, and the merge keeps at most 50", async () => {
  await keepLocal(["shinano"]);
  let writes = account(["shinano", "rusk"]);
  expect(slugs(await accountOwned())).toEqual(["shinano", "rusk"]);
  expect(writes).toEqual([]);
  expect(store.has("ownedAvatars")).toBe(false);

  const held = Array.from({ length: 49 }, (_, i) => `a${i}`);
  await keepLocal(["x", "y"]);
  writes = account(held);
  expect(slugs(await accountOwned())).toEqual([...held, "x"]);
  expect(writes).toEqual([[...held, "x"]]);
});

test("a merge the account refuses keeps both lists; an account that cannot be read rejects", async () => {
  await keepLocal(["kipfel"]);
  account(["rusk"], { refuse: true });
  expect(slugs(await accountOwned())).toEqual(["rusk"]);
  expect(store.has("ownedAvatars")).toBe(true);

  const writes = account(["rusk"], { down: true });
  await expect(accountOwned()).rejects.toThrow();
  expect(writes).toEqual([]);
  expect(store.has("ownedAvatars")).toBe(true);
});

test("signed in, a change writes the account's whole list and not this browser; a refused one is put back", async () => {
  const writes = account(["rusk"]);
  setOwnedAccount([av("rusk")]);
  await saveOwned([av("rusk"), av("mayo")]);
  expect(writes).toEqual([["rusk", "mayo"]]);
  expect(slugs(ownedNow())).toEqual(["rusk", "mayo"]);
  expect(store.has("ownedAvatars")).toBe(false);

  account(["rusk", "mayo"], { refuse: true });
  const saving = saveOwned([av("rusk")]);
  // shown at once
  expect(slugs(ownedNow())).toEqual(["rusk"]);
  expect(
    await saving.then(
      () => "saved",
      () => "refused",
    ),
  ).toBe("refused");
  expect(slugs(ownedNow())).toEqual(["rusk", "mayo"]);
});

test("signed out, the list is this browser's", async () => {
  const writes = account([]);
  setOwnedAccount(null);
  await saveOwned([av("mayo")]);
  expect(writes).toEqual([]);
  expect(slugs(ownedNow())).toEqual(["mayo"]);
  expect(JSON.parse(store.get("ownedAvatars") ?? "[]")).toEqual([av("mayo")]);
});

test("an unread account never falls back to guest storage or accepts a replacement", async () => {
  await keepLocal(["kipfel"]);
  setOwnedAccount(undefined);
  expect(ownedNow()).toBeUndefined();
  await expect(saveOwned([av("mayo")])).rejects.toThrow();
  expect(JSON.parse(store.get("ownedAvatars") ?? "[]")).toEqual([av("kipfel")]);
});

test("signing out cancels queued writes and ignores an old account's late response", async () => {
  setOwnedAccount([av("rusk")]);
  const reply = Promise.withResolvers<Response>();
  const sent = Promise.withResolvers<void>();
  let requests = 0;
  globalThis.fetch = (async () => {
    requests++;
    sent.resolve();
    return reply.promise;
  }) as unknown as typeof fetch;
  const first = saveOwned([av("rusk"), av("kipfel")]);
  await sent.promise;
  const queued = saveOwned([av("kipfel")]);
  // Observe rejections before the abort, as the UI callers do.
  const settled = Promise.allSettled([first, queued]);
  clearOwned();
  setOwnedAccount([av("manuka")]);
  reply.resolve(Response.json({ items: [av("rusk"), av("kipfel")] }));
  await settled;
  expect(requests).toBe(1);
  expect(slugs(ownedNow())).toEqual(["manuka"]);

  // A failed write in the new account must not restore the previous account's list.
  account(["manuka"], { refuse: true });
  await expect(saveOwned([av("mayo")])).rejects.toThrow();
  expect(slugs(ownedNow())).toEqual(["manuka"]);
});

test("an old merge cannot write after sign-out or erase a new guest's list", async () => {
  await keepLocal(["kipfel"]);
  const reply = Promise.withResolvers<Response>();
  let requests = 0;
  globalThis.fetch = (async () => {
    requests++;
    return reply.promise;
  }) as unknown as typeof fetch;
  const merging = accountOwned();
  const settled = Promise.allSettled([merging]);
  clearOwned();
  await keepLocal(["mayo"]);
  reply.resolve(Response.json({ items: [av("rusk")] }));
  await settled;
  expect(requests).toBe(1);
  expect(slugs(ownedNow())).toEqual(["mayo"]);
});

test("after signing out, signing in as another account leaves that account's list unchanged", async () => {
  // a visitor's list joins the first account at sign-in
  await keepLocal(["kipfel"]);
  account(["rusk"]);
  setOwnedAccount(await accountOwned());
  expect(slugs(ownedNow())).toEqual(["rusk", "kipfel"]);

  // signing out shows and keeps nothing of it
  clearOwned();
  setOwnedAccount(null);
  expect(ownedNow()).toEqual([]);
  expect(store.has("ownedAvatars")).toBe(false);

  // the next account's list is read as it is, and nothing is written to it
  const writes = account(["manuka"]);
  setOwnedAccount(await accountOwned());
  expect(slugs(ownedNow())).toEqual(["manuka"]);
  expect(writes).toEqual([]);
});

test("a page the last session left signed in shows no list until the session answers", async () => {
  // a fresh copy of the module: the others' afterEach has already answered the session of this one
  const fresh: typeof import("./owned-avatars") = await import(
    `./owned-avatars?wait=${Date.now()}`
  );
  store.set("ownedAvatars", JSON.stringify([av("kipfel")]));
  document.documentElement.dataset.account = "in";
  try {
    expect(fresh.ownedNow()).toBeUndefined();
    fresh.setOwnedAccount([av("rusk")]);
    expect(slugs(fresh.ownedNow())).toEqual(["rusk"]);
  } finally {
    delete document.documentElement.dataset.account;
  }
});

test("an unread account sends nothing; a change keeps at most 50", async () => {
  let writes = account(["rusk"]);
  setOwnedAccount(undefined);
  await expect(saveOwned([av("mayo")])).rejects.toThrow();
  expect(writes).toEqual([]);

  writes = account([]);
  setOwnedAccount([]);
  await saveOwned(Array.from({ length: 51 }, (_, i) => av(`a${i}`)));
  expect(writes[0]).toHaveLength(50);
});

test("changes are written one at a time, and an earlier answer does not replace a later change", async () => {
  setOwnedAccount([av("rusk")]);
  const first = Promise.withResolvers<Response>();
  const sent: string[][] = [];
  globalThis.fetch = (async (_: string, init?: RequestInit) => {
    const slugs = JSON.parse(String(init?.body)).slugs as string[];
    sent.push(slugs);
    return sent.length === 1
      ? first.promise
      : Response.json({ items: slugs.map(av) });
  }) as unknown as typeof fetch;
  const one = saveOwned([av("rusk"), av("kipfel")]);
  const two = saveOwned([av("kipfel")]);
  await Promise.resolve();
  expect(sent).toHaveLength(1);
  first.resolve(Response.json({ items: [av("rusk"), av("kipfel")] }));
  await one;
  // the second change still shows while its own write is out
  expect(slugs(ownedNow())).toEqual(["kipfel"]);
  await two;
  expect(sent).toEqual([["rusk", "kipfel"], ["kipfel"]]);
  expect(slugs(ownedNow())).toEqual(["kipfel"]);
});

test("a new session's change does not wait for the last session's write", async () => {
  setOwnedAccount([av("rusk")]);
  globalThis.fetch = (() =>
    new Promise<Response>(() => {})) as unknown as typeof fetch;
  const stuck = saveOwned([av("mayo")]);
  stuck.catch(() => {});
  // the old write is out, and its fetch never answers
  await Promise.resolve();
  const writes = account([]);
  setOwnedAccount([]);
  await saveOwned([av("kipfel")]);
  expect(writes).toEqual([["kipfel"]]);
});

test("a merge cut off by signing out rejects, and signing out clears this browser's list", async () => {
  await keepLocal(["kipfel"]);
  globalThis.fetch = (async (_: string, init?: RequestInit) =>
    init?.method === "PUT"
      ? new Promise<Response>((_, reject) =>
          init.signal?.addEventListener("abort", () =>
            reject(init.signal?.reason),
          ),
        )
      : Response.json({ items: [av("rusk")] })) as unknown as typeof fetch;
  const merging = accountOwned();
  const settled = merging.then(
    () => "answered",
    () => "rejected",
  );
  await new Promise((r) => setTimeout(r, 0));
  // the merge has not answered, so this browser still holds its list; signing out clears it
  clearOwned();
  expect(await settled).toBe("rejected");
  expect(store.has("ownedAvatars")).toBe(false);
});

test("a signed-in page that becomes visible reads the account again; its own change being written wins", async () => {
  // a guest's page reads nothing
  let requests = 0;
  globalThis.fetch = (async () => {
    requests++;
    return Response.json({ items: [] });
  }) as unknown as typeof fetch;
  await refreshOwned();
  expect(requests).toBe(0);

  // another page added mayo since this one read the account
  account(["rusk", "mayo"]);
  setOwnedAccount([av("rusk")]);
  await refreshOwned();
  expect(slugs(ownedNow())).toEqual(["rusk", "mayo"]);

  // this page's change is still being written: the list read cannot replace it
  const put = Promise.withResolvers<Response>();
  globalThis.fetch = (async (_: string, init?: RequestInit) =>
    init?.method === "PUT"
      ? put.promise
      : Response.json({ items: [av("rusk")] })) as unknown as typeof fetch;
  const saving = saveOwned([av("kipfel")]);
  await refreshOwned();
  expect(slugs(ownedNow())).toEqual(["kipfel"]);

  // a read that started before the change and answers after its write
  const get = Promise.withResolvers<Response>();
  put.resolve(Response.json({ items: [av("kipfel")] }));
  await saving;
  globalThis.fetch = (async (_: string, init?: RequestInit) =>
    init?.method === "PUT"
      ? Response.json({ items: [av("manuka")] })
      : get.promise) as unknown as typeof fetch;
  const reading = refreshOwned();
  await saveOwned([av("manuka")]);
  get.resolve(Response.json({ items: [av("kipfel")] }));
  await reading;
  expect(slugs(ownedNow())).toEqual(["manuka"]);

  // once this page's writes are answered, saved or refused, the next read counts again
  account(["manuka"], { refuse: true });
  await expect(saveOwned([av("rusk")])).rejects.toThrow();
  account(["manuka", "mayo"]);
  await refreshOwned();
  expect(slugs(ownedNow())).toEqual(["manuka", "mayo"]);

  // a read that answers after a later one is dropped
  const slow = Promise.withResolvers<Response>();
  let reads = 0;
  globalThis.fetch = (async () =>
    ++reads === 1
      ? slow.promise
      : Response.json({
          items: [av("manuka"), av("mayo"), av("rusk")],
        })) as unknown as typeof fetch;
  const older = refreshOwned();
  await refreshOwned();
  slow.resolve(Response.json({ items: [av("manuka")] }));
  await older;
  expect(slugs(ownedNow())).toEqual(["manuka", "mayo", "rusk"]);
});

test("a read of the last session's account, or behind its unanswered write, does not hold back the next session", async () => {
  // the last session's write never answers
  setOwnedAccount([av("rusk")]);
  globalThis.fetch = (() =>
    new Promise<Response>(() => {})) as unknown as typeof fetch;
  saveOwned([av("mayo")]).catch(() => {});
  await Promise.resolve();
  account(["kipfel"]);
  setOwnedAccount([]);
  await refreshOwned();
  expect(slugs(ownedNow())).toEqual(["kipfel"]);

  // a read that answers after the session changed is dropped
  const get = Promise.withResolvers<Response>();
  globalThis.fetch = (() => get.promise) as unknown as typeof fetch;
  const reading = refreshOwned();
  setOwnedAccount([av("manuka")]);
  get.resolve(Response.json({ items: [av("kipfel")] }));
  await reading;
  expect(slugs(ownedNow())).toEqual(["manuka"]);
});

test("a page signed out in another tab stops writing; signing out forgets a filter by all owned avatars", async () => {
  setOwnedAccount([av("rusk"), av("kipfel")]);
  globalThis.fetch = (async () =>
    Response.json(
      { status: 401, code: "sign_in_required" },
      { status: 401 },
    )) as unknown as typeof fetch;
  await refreshOwned();
  expect(ownedNow()).toBeUndefined();
  await expect(saveOwned([av("mayo")])).rejects.toThrow();

  // the pick of every owned avatar goes; a pick of another avatar stays
  setOwnedAccount([av("rusk"), av("kipfel")]);
  store.set("myAvatar", "kipfel+rusk");
  clearOwned();
  expect(store.has("myAvatar")).toBe(false);
  setOwnedAccount([av("rusk"), av("kipfel")]);
  store.set("myAvatar", "mayo");
  clearOwned();
  expect(store.get("myAvatar")).toBe("mayo");

  // the list shown before signing out decides, though a read during the sign-out left it unread
  setOwnedAccount(undefined);
  store.set("myAvatar", "kipfel+rusk");
  clearOwned([av("rusk"), av("kipfel")]);
  expect(store.has("myAvatar")).toBe(false);
});
