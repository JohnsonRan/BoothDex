"use client";
// App root for every route: the Astryx theme and component catalogue, Next.js links, and the site's own
// message lookup and preferences. Settings come from the cookie, read on the server; changing one writes the
// cookie, and the server renders the page again in the new language or currency.

import { InternationalizationProvider } from "@astryxdesign/core/i18n";
import { LinkProvider } from "@astryxdesign/core/Link";
import { Theme } from "@astryxdesign/core/theme";
import Link from "next/link";
import { useRouter } from "next/navigation";
import {
  type ComponentProps,
  createContext,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  useTransition,
} from "react";
import { defaultThemeSlug, themes } from "@/astryx-themes";
import "@/lib/icons";
import type { Dict, UiLang } from "@/lib/messages";
import { savePreferences } from "@/lib/preferences";
import {
  LOCALES,
  parseSettings,
  SETTINGS_COOKIE,
  type Settings,
  type Translate,
  translate,
} from "@/lib/settings-core";
import { ToastHost } from "./toasts";
import { PassHost } from "./verification/pass-host";

type Ui = {
  ui: UiLang;
  t: Translate;
  settings: Settings;
  /** saves a change in the cookie for a year and applies it without a reload */
  update: (patch: Partial<Settings>) => void;
};
const UiContext = createContext<Ui | null>(null);

/** master's localStorage key for the settings, before they moved to the cookie */
const LEGACY_SETTINGS = "settings";

type Look = Pick<Settings, "theme" | "black" | "motion">;

/** Astryx's private mark, through 0.7.21 (core privateAttributes/reducedMotion.stylex.ts): its script motion that holds
 *  an element (the animator, Carousel, Dialog, sheets, press feedback) reduces the motion of every element inside it.
 *  On <body>, as the root Theme rewrites the one on <html> whenever it renders a mode. */
const ASTRYX_REDUCED_MOTION = "data-astryx-reduced-motion";

/** Keeps <meta name="color-scheme"> aligned with the active or system theme. */
function showColorScheme(theme: Settings["theme"]) {
  const meta = document.querySelector?.('meta[name="color-scheme"]');
  if (meta)
    meta.setAttribute("content", theme === "system" ? "light dark" : theme);
}

/** Puts a colour mode and reduced motion on <html> and the root Theme's element at once, ahead of the render that
 *  follows (globals.css lets these attributes alone set the colour scheme; the CSS and lib/motion.ts read
 *  data-motion). */
function showLook({ theme, black, motion }: Look) {
  const html = document.documentElement;
  html.toggleAttribute("data-black", black === "on");
  if (motion === "reduce") html.dataset.motion = motion;
  else delete html.dataset.motion;
  // Astryx's script motion reads its mark on <body> (the root Theme rewrites <html>): set in the same task
  document.body.toggleAttribute(ASTRYX_REDUCED_MOTION, motion === "reduce");
  for (const el of [html, html.querySelector("body [data-astryx-theme]")]) {
    if (!el) continue;
    if (theme === "system") el.removeAttribute("data-theme");
    else el.setAttribute("data-theme", theme);
  }
  showColorScheme(theme);
  showChrome();
}

/** Gives the browser's bar (theme-color, layout.tsx viewport) the background of the page's AppShell as now shown. */
function showChrome() {
  const shell = document.querySelector(".astryx-app-shell");
  if (!shell) return;
  const color = getComputedStyle(shell).backgroundColor;
  for (const meta of document.querySelectorAll('meta[name="theme-color"]'))
    meta.setAttribute("content", color);
}

/** Disables automatic prefetching on Next.js links: with cacheComponents enabled, concurrent prefetches of
 *  `/`, `/?view=favorites` and `/?view=recent` overwrite the same `/` segment entry in the client router cache,
 *  and prefetching `/?view=favorites` while signed out issues a 401 request before any click. */
export function AppLink({
  prefetch = false,
  ...props
}: ComponentProps<typeof Link>) {
  return <Link prefetch={prefetch} {...props} />;
}

export function Providers({
  settings: fromServer,
  messages,
  catalogue,
  children,
}: {
  settings: Settings;
  /** the site's strings in the visitor's language (lib/dictionaries.ts) */
  messages: Dict;
  /** the component library's strings for this language (English is built in) */
  catalogue?: Record<string, string>;
  children: React.ReactNode;
}) {
  const router = useRouter();
  const [, startTransition] = useTransition();
  // the mode applies at once on the client; the rest is rendered on the server
  const [look, setLook] = useState<Look>({
    theme: fromServer.theme,
    black: fromServer.black,
    motion: fromServer.motion,
  });
  const locale = LOCALES[fromServer.ui];
  // what the cookie holds: a second change made before the first one's render arrives builds on it
  const written = useRef(fromServer);
  const value = useMemo<Ui>(() => {
    const settings = { ...fromServer, ...look };
    const save = (patch: Partial<Settings>) => {
      const next = { ...written.current, ...patch };
      written.current = next;
      const secure =
        typeof location !== "undefined" && location.protocol === "https:"
          ? "; secure"
          : "";
      // biome-ignore lint/suspicious/noDocumentCookie: the server reads this cookie; Cookie Store is not in every browser
      document.cookie = `${SETTINGS_COOKIE}=${encodeURIComponent(JSON.stringify(next))}; path=/; max-age=31536000; samesite=lax${secure}`;
      // signed in, the account keeps them too (lib/preferences.ts)
      savePreferences(patch);
      if (patch.theme || patch.black || patch.motion) {
        const shown = {
          theme: next.theme,
          black: next.black,
          motion: next.motion,
        };
        showLook(shown);
        // the new look then reaches every Icon and setting in a transition: an urgent update hydrated the page's
        // pending content (site-frame's Activity) in one long task, up to 1 s at 4x CPU
        startTransition(() => setLook(shown));
      }
      // the filters' place is the server's layout (catalog/home-screen.tsx)
      if (patch.ui || patch.content || patch.currency || patch.filters)
        startTransition(() => router.refresh());
    };
    return {
      ui: settings.ui,
      t: translate(messages),
      settings,
      update: save,
    };
  }, [fromServer, messages, look, router]);

  // the bar follows the mode the page opened in (a pinned one, from the head script or the server) and then the
  // system's mode while that is followed. Read when the browser is idle: the computed colour makes it style the
  // whole page at once, which during hydration it would do again for the next frame
  const mode = look.theme;
  useEffect(() => {
    showColorScheme(mode);
    const idle =
      "requestIdleCallback" in window
        ? requestIdleCallback(showChrome, { timeout: 2000 })
        : setTimeout(showChrome, 200);
    const dark = matchMedia("(prefers-color-scheme: dark)");
    if (mode === "system") dark.addEventListener("change", showChrome);
    return () => {
      if ("cancelIdleCallback" in window) cancelIdleCallback(idle as number);
      else clearTimeout(idle);
      dark.removeEventListener("change", showChrome);
    };
  }, [mode]);

  // the language the page is rendered in, also when it came from Accept-Language rather than the cookie
  useEffect(() => {
    document.documentElement.lang = locale;
  }, [locale]);

  const reduced = look.motion === "reduce";
  useEffect(() => {
    document.body.toggleAttribute(ASTRYX_REDUCED_MOTION, reduced);
  }, [reduced]);

  // visitors from before the cookie existed: their settings move over from localStorage once, as on master
  const { update } = value;
  useEffect(() => {
    try {
      const old = localStorage.getItem(LEGACY_SETTINGS);
      if (old === null) return;
      localStorage.removeItem(LEGACY_SETTINGS);
      if (
        document.cookie
          .split("; ")
          .some((c) => c.startsWith(`${SETTINGS_COOKIE}=`))
      )
        return;
      const saved = parseSettings(old, navigator.language);
      const patch = Object.fromEntries(
        Object.entries(saved).filter(
          ([k, v]) => written.current[k as keyof Settings] !== v,
        ),
      );
      if (Object.keys(patch).length) update(patch);
    } catch {}
  }, [update]);

  return (
    <Theme theme={themes[defaultThemeSlug]} mode={mode}>
      <InternationalizationProvider
        locale={locale}
        messages={catalogue ? { [locale]: catalogue } : undefined}
      >
        <LinkProvider component={AppLink}>
          {/* the static layout cannot know a language read from Accept-Language: set while the page is parsed,
              not by the effect after hydration, whose change restyles the whole document */}
          <script
            // biome-ignore lint/security/noDangerouslySetInnerHtml: static inline script, no user input
            dangerouslySetInnerHTML={{
              __html: `document.documentElement.lang=${JSON.stringify(locale)}`,
            }}
          />
          <UiContext value={value}>
            <PassHost />
            <ToastHost>{children}</ToastHost>
          </UiContext>
        </LinkProvider>
      </InternationalizationProvider>
    </Theme>
  );
}

/** The interface language, its message lookup and the visitor's settings. */
export function useUi(): Ui {
  const ui = useContext(UiContext);
  if (!ui) throw new Error("useUi outside Providers");
  return ui;
}
