"use client";
// The visitor's session on every route, as master's use-account.ts: who is signed in, their favourites, and the
// items they opened and the avatars they own (in the account when signed in, else in this browser). The frame provides it
// (site-frame.tsx); the account button, the favourite buttons, the viewed marks and the recent view read it.
// Notices are the site's toasts (components/toasts.tsx), whose code loads with the first one.

import { useRouter } from "next/navigation";
import {
  createContext,
  startTransition,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useUi } from "@/components/providers";
import { useToast } from "@/components/toasts";
import { ApiError, api, fetchAccount } from "@/lib/api";
import { parseFilters } from "@/lib/catalog";
import { Lazy, lazySurface } from "@/lib/lazy";
import type { MessageKey } from "@/lib/messages";
import {
  accountOwned,
  clearOwned,
  ownedNow,
  picksOwned,
  setOwnedAccount,
} from "@/lib/owned-avatars";
import { accountPatch, setPreferenceSync } from "@/lib/preferences";
import { keepSessionHint, SIGNED_IN } from "@/lib/session-hint";
import {
  addViewed,
  loadViewed,
  recordLocalView,
  saveViewed,
  sendView,
} from "@/lib/viewed";

const SignInDialog = lazySurface(() =>
  import("@/components/frame/sign-in").then((m) => m.SignInDialog),
);

export const preloadSignIn = SignInDialog.preload;

export type Me = {
  id: number;
  username: string;
  email: string;
  display_name: string;
  is_admin: boolean;
  preferences: Record<string, string>;
};

type Session = {
  /** undefined until the first answer, then the account or null (signed out) */
  me: Me | null | undefined;
  /** the favourites the hearts show: the account's, or while they load, the hearts pressed meanwhile; null signed out */
  favs: Set<number> | null;
  /** opened items, newest first; null until read */
  viewed: number[] | null;
  /** reads the session again (after signing in) */
  reload: () => void;
  openSignIn: (after?: () => void) => void;
  signOut: () => Promise<void>;
  toggleFav: (id: number) => void;
  /** remembers an opened item: in the account when signed in, otherwise in this browser */
  recordView: (id: number) => void;
  clearViewed: () => Promise<void>;
  notify: (key: MessageKey, type?: "error") => void;
};

const Ctx = createContext<Session | null>(null);

export function AccountProvider({ children }: { children: React.ReactNode }) {
  const { t, settings, update } = useUi();
  const toast = useToast();
  const router = useRouter();
  // read inside the loader, which must not run again when a setting changes
  const ui = useRef({ settings, update });
  ui.current = { settings, update };
  const [me, setMe] = useState<Me | null>();
  const [favs, setFavs] = useState<Set<number> | null>(null);
  // hearts pressed before the account's favourites were read, and the state each was left in
  const [early, setEarly] = useState<Map<number, boolean> | null>(null);
  const [viewed, setViewed] = useState<number[] | null>(null);
  const [signIn, setSignIn] = useState<boolean>();
  const afterSignIn = useRef<(() => void) | null>(null);
  const openSignIn = useCallback((after?: () => void) => {
    afterSignIn.current = after ?? null;
    setSignIn(true);
  }, []);
  // info confirms or explains, error reports a failure; one toast per message: raising it again replaces it
  const notify = useCallback(
    (key: MessageKey, type?: "error") =>
      toast({ body: t(key), type, uniqueID: key }),
    [toast, t],
  );
  // the latest load; answers to older ones are dropped
  const loads = useRef(0);
  // while a load reads the account's views, the items opened meanwhile, oldest first: the read may predate them
  const openedDuringLoad = useRef<number[] | null>(null);
  // the last view this tab sent to the account
  const lastSent = useRef<{ id: number; at: number } | null>(null);

  const load = useCallback(async () => {
    const gen = ++loads.current;
    lastSent.current = null;
    openedDuringLoad.current = [];
    // the first read shares the request other callers make on load; later ones (sign-in, sign-out) start fresh
    const user = await fetchAccount<Me>({ fresh: gen > 1 }).catch(() => null);
    if (gen !== loads.current) return;
    // in transitions: the page's boundaries that have not hydrated yet wait for their code instead of being
    // drawn again from nothing
    startTransition(() => {
      setMe(user);
      if (!user) {
        setFavs(null);
        setViewed(loadViewed().map(([id]) => id));
      }
    });
    keepSessionHint(!!user);
    setPreferenceSync(false);
    if (!user) {
      openedDuringLoad.current = null;
      setOwnedAccount(null);
      return;
    }
    // the account's settings replace this browser's; changes from now on are sent back
    const patch = accountPatch(user.preferences, ui.current.settings);
    if (Object.keys(patch).length) ui.current.update(patch);
    setPreferenceSync(true);
    // what this browser opened while signed out moves into the account
    const local = loadViewed();
    if (local.length)
      await api("/api/v1/me/views", {
        method: "POST",
        json: { views: local.map(([id, at]) => ({ id, at })) },
        priority: "low",
      })
        .then(() => saveViewed([]))
        .catch(() => {});
    const ids = (path: string) =>
      api<{ ids: number[] }>(path).catch(() => ({ ids: [] as number[] }));
    const [views, favourites, owned] = await Promise.all([
      ids("/api/v1/me/views"),
      ids("/api/v1/me/favorites/ids"),
      // an account that cannot be read stays unread (undefined), so no change overwrites it
      accountOwned().catch(() => undefined),
    ]);
    if (gen !== loads.current) return;
    setOwnedAccount(owned);
    const opened = openedDuringLoad.current ?? [];
    openedDuringLoad.current = null;
    startTransition(() => {
      setViewed(opened.reduce((v, id) => addViewed(v, id), views.ids));
      setFavs(new Set(favourites.ids));
    });
  }, []);
  useEffect(() => {
    load();
  }, [load]);

  // saves favourite `id` as `on`: shown at once, put back if the API refuses
  const saveFav = useCallback(
    (id: number, on: boolean) => {
      const set = (s: Set<number> | null, add: boolean) => {
        const next = new Set(s);
        if (add) next.add(id);
        else next.delete(id);
        return next;
      };
      setFavs((s) => set(s, on));
      api(`/api/v1/me/favorites/${id}`, {
        method: on ? "PUT" : "DELETE",
      }).catch((e) => {
        setFavs((s) => set(s, !on));
        if (e instanceof ApiError && e.status === 401) {
          notify("fav.needSignIn", "error");
          openSignIn();
        } else {
          notify("fav.failed", "error");
        }
      });
    },
    [notify, openSignIn],
  );

  // once the session has answered, the hearts pressed while it loaded are saved where they differ from the account
  useEffect(() => {
    if (!early || me === undefined || (me && !favs)) return;
    setEarly(null);
    if (!me || !favs) {
      openSignIn();
      return;
    }
    for (const [id, on] of early) if (favs.has(id) !== on) saveFav(id, on);
  }, [early, me, favs, openSignIn, saveFav]);

  // the hearts pressed meanwhile turn at once when this browser's last session was signed in; otherwise they wait
  // for the session's answer, which is most likely the sign-in notice
  const shownFavs = useMemo(
    () =>
      favs ??
      (early && document.documentElement.dataset.account === SIGNED_IN
        ? new Set([...early].filter(([, on]) => on).map(([id]) => id))
        : null),
    [favs, early],
  );

  const reload = useCallback(() => {
    load();
    router.refresh();
  }, [load, router]);

  const value = useMemo<Session>(
    () => ({
      me,
      favs: shownFavs,
      viewed,
      notify,
      reload,
      openSignIn,
      signOut: async () => {
        const owned = ownedNow() ?? [];
        await api("/api/v1/auth/logout", { method: "POST" }).catch(() => {});
        clearOwned(owned);
        await load();
        // the favourites and for-you views belong to the account, and so does a filter by all its avatars
        const { view, avatar } = parseFilters(location.search);
        if (
          view === "favourites" ||
          view === "for-you" ||
          picksOwned(avatar, owned)
        )
          router.replace("/");
        else router.refresh();
      },
      toggleFav: (id) => {
        if (favs) return saveFav(id, !favs.has(id));
        if (me === null) return openSignIn();
        // the session or the favourites still loading: kept until they are read, then saved or answered with the
        // sign-in dialog
        setEarly((m) => new Map(m).set(id, !(m?.get(id) ?? false)));
      },
      recordView: (id) => {
        openedDuringLoad.current?.push(id);
        setViewed((v) => addViewed(v ?? [], id));
        if (me) {
          const now = Date.now();
          if (sendView(lastSent.current, id, now)) {
            lastSent.current = { id, at: now };
            api("/api/v1/me/views", {
              method: "POST",
              json: { views: [{ id }] },
              priority: "low",
            }).catch(() => {
              lastSent.current = null;
            });
          }
        } else recordLocalView(id);
      },
      clearViewed: async () => {
        try {
          if (me) await api("/api/v1/me/views", { method: "DELETE" });
          else saveViewed([]);
          setViewed([]);
        } catch {
          notify("recent.clearFailed", "error");
        }
      },
    }),
    [
      me,
      favs,
      shownFavs,
      saveFav,
      viewed,
      notify,
      load,
      reload,
      openSignIn,
      router,
    ],
  );

  return (
    <Ctx value={value}>
      {children}
      {/* one sign-in dialog shared across SiteNav, Toolbar, favourite buttons, SignInRequired and Account */}
      {signIn !== undefined && (
        <Lazy
          surface={SignInDialog}
          isOpen={signIn}
          onOpenChange={(open) => {
            setSignIn(open);
            if (!open) afterSignIn.current = null;
          }}
          onSignedIn={() => {
            const after = afterSignIn.current;
            afterSignIn.current = null;
            setSignIn(false);
            if (after) {
              load();
              after();
            } else {
              reload();
            }
          }}
        />
      )}
    </Ctx>
  );
}

export function useAccount(): Session {
  const s = useContext(Ctx);
  if (!s) throw new Error("useAccount outside AccountProvider");
  return s;
}
