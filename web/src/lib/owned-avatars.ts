// The avatars the visitor owns, kept in this browser. Settings registers them (settings/owned-avatars.tsx); the
// avatar strip offers them as one pick and the results mark the items that fit one (catalog/results/fit-marks.tsx).
// Each entry keeps the names and picture, so an avatar past the strip's first cards still shows without a request.

import { useSyncExternalStore } from "react";
import { type Avatar, avatarSlugs, joinAvatars } from "./catalog";

const KEY = "ownedAvatars";
/** As many as one `avatars=` list holds (crates/api/src/params.rs `MAX_AVATARS`). */
export const OWNED_MAX = 50;

const NONE: Avatar[] = [];
let cache: Avatar[] | undefined;
const listeners = new Set<() => void>();

const isAvatar = (v: unknown): v is Avatar =>
  typeof v === "object" &&
  v !== null &&
  typeof (v as Avatar).slug === "string" &&
  typeof (v as Avatar).en === "string";

function read(): Avatar[] {
  if (cache) return cache;
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    cache = Array.isArray(v) ? v.filter(isAvatar).slice(0, OWNED_MAX) : NONE;
  } catch {
    cache = NONE;
  }
  return cache;
}

export function saveOwned(list: Avatar[]) {
  cache = list.slice(0, OWNED_MAX).map(({ slug, en, ja, ko, image_url }) => ({
    slug,
    en,
    ja,
    ko,
    image_url,
  }));
  try {
    if (cache.length) localStorage.setItem(KEY, JSON.stringify(cache));
    else localStorage.removeItem(KEY);
  } catch {
    // storage full or blocked (private mode): the list lasts this page only
  }
  for (const l of listeners) l();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  // another tab changed the list
  const storage = (e: StorageEvent) => {
    if (e.key !== KEY) return;
    cache = undefined;
    listener();
  };
  window.addEventListener("storage", storage);
  return () => {
    listeners.delete(listener);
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

/** The owned avatars in the order they were added; undefined until this browser's list is read (the server render
 * and hydration). */
export function useOwnedAvatarsRead(): Avatar[] | undefined {
  return useSyncExternalStore(subscribe, read, () => undefined);
}

/** The owned avatars in the order they were added; none in the server render. */
export function useOwnedAvatars(): Avatar[] {
  return useOwnedAvatarsRead() ?? NONE;
}
