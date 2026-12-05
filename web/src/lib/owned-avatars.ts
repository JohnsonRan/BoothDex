// The avatars the visitor owns. Signed in, the list is the account's (/api/v1/me/avatars): each change writes the
// whole list, and a page reads it again when it becomes visible, so it holds another page's changes. Signed out, it
// is kept in this browser. At sign-in this browser's list joins the account's and leaves the browser; signing out
// clears it, so a shared computer neither shows it nor merges it into the next account.
// Settings registers them (settings/owned-avatars.tsx); the avatar strip offers them as one pick and the results
// mark the items that fit one (catalog/results/fit-marks.tsx). Each entry keeps the names and picture, so an avatar
// past the strip's first cards still shows without a request.

import { useSyncExternalStore } from "react";
import { ApiError, api } from "./api";
import type { LinkedAvatar } from "./api-types";
import { type Avatar, avatarSlugs, joinAvatars, MY_AVATAR } from "./catalog";
import { SIGNED_IN } from "./session-hint";

const KEY = "ownedAvatars";
/** As many as one search takes in `avatar` and the account keeps (the API's `MAX_AVATARS`). */
export const OWNED_MAX = 50;
const PATH = "/api/v1/me/avatars";

const NONE: Avatar[] = [];
/** this browser's list, once read */
let cache: Avatar[] | undefined;
/** The account's list, null for a guest, undefined while the account cannot be read. */
let account: Avatar[] | null | undefined = null;
/** Abort old reads, merges and queued writes before the session can change. */
let session = new AbortController();
/** the account's list as last stored */
let stored: Avatar[] = NONE;
/** whether the session has answered: until then a page the last session left signed in waits for the account */
let known = false;
/** the account's writes, one at a time in the order made, so the last change is the one kept */
let writes: Promise<unknown> = Promise.resolve();
/** this session's writes not yet answered, and its changes and reads so far: a read of the account started before
 *  a write ends, or before a later change or read, may hold a list older than the one shown */
let pending = 0;
let changes = 0;
const listeners = new Set<() => void>();
const changed = () => {
  for (const l of listeners) l();
};

const isAvatar = (v: unknown): v is Avatar =>
  typeof v === "object" &&
  v !== null &&
  typeof (v as Avatar).slug === "string" &&
  typeof (v as Avatar).en === "string";

const entry = ({ slug, en, ja, ko, image_url }: Avatar): Avatar => ({
  slug,
  en,
  ja,
  ko,
  image_url,
});

function readLocal(): Avatar[] {
  if (cache) return cache;
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    cache = Array.isArray(v) ? v.filter(isAvatar).slice(0, OWNED_MAX) : NONE;
  } catch {
    cache = NONE;
  }
  return cache;
}

function writeLocal(list: Avatar[]) {
  cache = list;
  try {
    if (list.length) localStorage.setItem(KEY, JSON.stringify(list));
    else localStorage.removeItem(KEY);
  } catch {
    // storage full or blocked (private mode): the list lasts this page only
  }
}

/** The owned avatars as shown now (the hooks' snapshot): the account's, or this browser's; undefined while a page the
 *  last session left signed in waits for the session. */
export function ownedNow(): Avatar[] | undefined {
  if (account !== null) return account;
  if (!known && document.documentElement.dataset.account === SIGNED_IN)
    return undefined;
  return readLocal();
}

const put = (slugs: string[], signal: AbortSignal) =>
  api<{ items: LinkedAvatar[] }>(PATH, {
    method: "PUT",
    json: { slugs },
    signal,
  }).then((r) => r.items);

/** Saves the owned avatars: in the account when signed in, else in this browser. Shown at once; a refused write
 *  puts back the list last stored and rejects, for the caller to say so. */
export async function saveOwned(list: Avatar[]): Promise<void> {
  if (ownedNow() === undefined) throw new Error("Owned avatars are not loaded");
  const signal = session.signal;
  const next = list.slice(0, OWNED_MAX).map(entry);
  if (account === null) {
    writeLocal(next);
    changed();
    return Promise.resolve();
  }
  account = next;
  changes++;
  pending++;
  changed();
  const write = writes.then(() => {
    signal.throwIfAborted();
    return put(
      next.map((a) => a.slug),
      signal,
    );
  });
  writes = write.catch(() => {});
  return write.then(
    (items) => {
      signal.throwIfAborted();
      pending--;
      stored = items;
      // a later change shows already, and its own answer settles the list
      if (account === next) account = items;
      changed();
    },
    (e) => {
      signal.throwIfAborted();
      pending--;
      if (account === next) account = stored;
      changed();
      throw e;
    },
  );
}

/** The account's list once this browser's joins it: the account's first, then this browser's new ones, at most
 *  `OWNED_MAX`. An account that cannot be read rejects, so the session leaves the list unread rather than letting
 *  a change overwrite it. A merge the account refuses (an avatar since delisted, say) gives the account's list and
 *  keeps this browser's for the next sign-in. */
export async function accountOwned(): Promise<Avatar[]> {
  const signal = session.signal;
  const mine = await api<{ items: LinkedAvatar[] }>(PATH, { signal }).then(
    (r) => r.items,
  );
  signal.throwIfAborted();
  const have = new Set(mine.map((a) => a.slug));
  const added = readLocal().filter((a) => !have.has(a.slug));
  if (!added.length) {
    writeLocal(NONE);
    return mine;
  }
  const merged = [...mine, ...added].slice(0, OWNED_MAX);
  let saved: Avatar[];
  try {
    saved = await put(
      merged.map((a) => a.slug),
      signal,
    );
  } catch {
    signal.throwIfAborted();
    return mine;
  }
  signal.throwIfAborted();
  writeLocal(NONE);
  return saved;
}

/** Reads the account's list again, for a signed-in page that becomes visible: another page or browser may have
 *  changed it since this one read it, and this page's next change writes its whole list. A change of this page's
 *  still being written, or made while the list was read, wins over the list read, and so does a later read. */
export async function refreshOwned(): Promise<void> {
  if (!Array.isArray(account) || pending) return;
  const signal = session.signal;
  const at = ++changes;
  const items = await api<{ items: LinkedAvatar[] }>(PATH, { signal }).then(
    (r) => r.items,
    // signed out in another tab: this page's list belongs to no session, and writes nothing more
    (e) => (e instanceof ApiError && e.status === 401 ? null : undefined),
  );
  if (signal.aborted || changes !== at || items === undefined) return;
  if (items === null) return setOwnedAccount(undefined);
  account = items;
  stored = items;
  changed();
}

const onVisible = () => {
  if (document.visibilityState === "visible") refreshOwned();
};

/** A session boundary: undefined while loading, the account's list when read, null only for a known guest. */
export function setOwnedAccount(list: Avatar[] | null | undefined) {
  session.abort();
  session = new AbortController();
  writes = Promise.resolve();
  pending = 0;
  known = true;
  account = list;
  stored = list ?? NONE;
  changed();
}

/** Signing out: this browser keeps no owned avatars, nor the pick of all of them (`owned`, the list shown before
 *  signing out) as the avatar filter last used. */
export function clearOwned(owned: Avatar[] = ownedNow() ?? []) {
  try {
    if (picksOwned(localStorage.getItem(MY_AVATAR) ?? "", owned))
      localStorage.removeItem(MY_AVATAR);
  } catch {
    // storage blocked: nothing was kept
  }
  writeLocal(NONE);
  setOwnedAccount(null);
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  if (listeners.size === 1)
    document.addEventListener("visibilitychange", onVisible);
  // another tab changed this browser's list
  const storage = (e: StorageEvent) => {
    if (e.key !== KEY) return;
    cache = undefined;
    listener();
  };
  window.addEventListener("storage", storage);
  return () => {
    listeners.delete(listener);
    if (!listeners.size)
      document.removeEventListener("visibilitychange", onVisible);
    window.removeEventListener("storage", storage);
  };
}

/** The filter value that picks every owned avatar (`Filters.avatar`). */
export const ownedFilter = (owned: Avatar[]) =>
  joinAvatars(owned.map((a) => a.slug));

/** Whether a filter value picks exactly the owned avatars, in any order, as one pick of two or more: one owned avatar
 * is picked by its own card and option. */
export function picksOwned(avatar: string, owned: Avatar[]): boolean {
  const picked = avatarSlugs(avatar);
  return (
    owned.length > 1 &&
    picked.length === owned.length &&
    owned.every((a) => picked.includes(a.slug))
  );
}

/** The owned avatars in the order they were added; undefined until the list is read (the server render, hydration,
 * and a page the last session left signed in until the session answers). */
export function useOwnedAvatarsRead(): Avatar[] | undefined {
  return useSyncExternalStore(subscribe, ownedNow, () => undefined);
}

/** The owned avatars in the order they were added; none in the server render. */
export function useOwnedAvatars(): Avatar[] {
  return useOwnedAvatarsRead() ?? NONE;
}
