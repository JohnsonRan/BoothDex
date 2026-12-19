"use client";
// The top bar's preference controls, as on the Astryx site and doona lite (ColorModeToggle, LanguageMenu): ghost
// IconButtons with a tooltip; the menus are DropdownMenu radio groups. Every change is saved in the settings
// cookie and applies without a reload (Providers' `update`).

import { Button } from "@astryxdesign/core/Button";
import type { DropdownMenuTriggerProps } from "@astryxdesign/core/DropdownMenu";
import { useMediaQuery } from "@astryxdesign/core/hooks";
import { Icon } from "@astryxdesign/core/Icon";
import { IconButton } from "@astryxdesign/core/IconButton";
import { Languages, Moon, Sun } from "lucide-react";
import dynamic from "next/dynamic";
import { useUi } from "@/components/providers";
import { lateMenuButton } from "@/lib/late-menu";
import { type Currency, LOCALES, type Theme } from "@/lib/settings-core";

// the sign each currency is known by locally (Intl's narrow symbols repeat "$" and "¥" across currencies)
export const CURRENCY_SYMBOLS: Record<Currency, string> = {
  JPY: "¥",
  USD: "$",
  EUR: "€",
  GBP: "£",
  CNY: "¥",
  TWD: "NT$",
  HKD: "HK$",
  KRW: "₩",
  AUD: "A$",
  CAD: "C$",
  SGD: "S$",
  THB: "฿",
};

const loadMenus = () => import("./header-menus");

/** The language menu's button: a ghost IconButton like its neighbours. */
export function LanguageButton(props: Partial<DropdownMenuTriggerProps>) {
  const { t } = useUi();
  return (
    <IconButton
      {...props}
      label={t("nav.language")}
      tooltip={t("nav.language")}
      variant="ghost"
      icon={<Icon icon={Languages} size="sm" />}
    />
  );
}

/** The currency menu's button: the current code alone, a ghost button of the icon buttons' size beside them
 *  (template shell-top-nav, end actions); its name and the menu rows give symbol and full name. Prices other
 *  than yen are converted (≈) on the server. */
// one per interface language: constructing Intl.DisplayNames is costly, and every currency button renders it
const currencyNames = new Map<string, Intl.DisplayNames>();
const namesFor = (locale: string) => {
  let names = currencyNames.get(locale);
  if (!names) {
    names = new Intl.DisplayNames(locale, { type: "currency" });
    currencyNames.set(locale, names);
  }
  return names;
};

export function useCurrencyButton() {
  const { t, ui, settings } = useUi();
  const names = namesFor(LOCALES[ui]);
  const code = settings.currency;
  const label = t("nav.currency", { name: names.of(code) ?? code, c: code });
  return {
    names,
    button: {
      label,
      tooltip: label,
      variant: "ghost",
      children: code,
    } as const,
  };
}

function CurrencyButton() {
  return (
    <Button {...useCurrencyButton().button} {...lateMenuButton("currency")} />
  );
}

// The menus' code loads after the page, as the account menu's (account-button.tsx); until then each shows the
// button it opens from, which keeps a press for the menu (lib/late-menu.ts).

/** Interface language, a radio group (the item-text language is in Settings only). */
export const LanguageMenu = dynamic(
  () => loadMenus().then((m) => m.LanguageMenu),
  {
    ssr: false,
    loading: () => <LanguageButton {...lateMenuButton("language")} />,
  },
);

/** Display currency, a radio group. */
export const CurrencyMenu = dynamic(
  () => loadMenus().then((m) => m.CurrencyMenu),
  { ssr: false, loading: () => <CurrencyButton /> },
);

/** Next theme mode when toggling: reverts to "system" once the target matches the OS preference. */
export function toggledTheme(mode: Theme, prefersDark: boolean): Theme {
  const next: Theme =
    mode === "dark" || (mode === "system" && prefersDark) ? "light" : "dark";
  return next === (prefersDark ? "dark" : "light") ? "system" : next;
}

/** Flips light and dark relative to what is shown; without a saved choice the page follows the system. */
export function ColorModeToggle() {
  const { t, settings, update } = useUi();
  const prefersDark = useMediaQuery("(prefers-color-scheme: dark)");
  const mode = settings.theme;
  const isDark = mode === "dark" || (mode === "system" && prefersDark);
  const label = isDark ? t("theme.toLight") : t("theme.toDark");
  return (
    <IconButton
      label={label}
      tooltip={label}
      variant="ghost"
      icon={<Icon icon={isDark ? Sun : Moon} size="sm" />}
      onClick={() => update({ theme: toggledTheme(mode, prefersDark) })}
    />
  );
}
