"use client";
// The signed-in account menu, master's (account-menu.tsx:95-137) in Astryx: the trigger is the bar's account
// IconButton (trigger.tsx; DropdownMenu `renderTrigger`, as the bar's other menus); its data-driven rows form
// two groups: the account's lists, titled with the display name, then settings, the console (admins only) and
// Sign out. Saved searches live in the filter row
// (catalog/toolbar.tsx), as the table-filter template's saved views.

import {
  DropdownMenu,
  type DropdownMenuItemData,
  type DropdownMenuOption,
} from "@astryxdesign/core/DropdownMenu";
import { Icon } from "@astryxdesign/core/Icon";
import {
  Heart,
  History,
  LayoutDashboard,
  LogOut,
  type LucideIcon,
  Settings,
  Sparkles,
} from "lucide-react";
import { useFilterUrl } from "@/components/catalog/filter/filter-url";
import {
  FAVOURITES_PATCH,
  FOR_YOU_PATCH,
  RECENT_PATCH,
} from "@/components/frame/site-nav";
import { useUi } from "@/components/providers";
import { useLateMenu } from "@/lib/late-menu";
import { MENU_MAX_HEIGHT } from "@/lib/menu-height";
import { type Me, useAccount } from "./session";
import { AccountTrigger } from "./trigger";

const icon = (glyph: LucideIcon) => <Icon icon={glyph} size="sm" />;

export default function AccountMenu({
  me,
  onSettings,
}: {
  me: Me;
  onSettings: () => void;
}) {
  const { t } = useUi();
  const { signOut } = useAccount();
  const { apply } = useFilterUrl();
  const name = me.display_name || me.username;
  // a section title sits on the rows' inset; the menu's `header` is for controls and has none
  const lists: DropdownMenuItemData[] = [
    {
      label: t("title.forYou"),
      icon: icon(Sparkles),
      onClick: () => apply(FOR_YOU_PATCH),
    },
    {
      label: t("account.myFavourites"),
      icon: icon(Heart),
      // the account's whole list: the search, shop, avatar and categories are cleared, as on master
      onClick: () => apply(FAVOURITES_PATCH),
    },
    {
      label: t("account.recent"),
      icon: icon(History),
      // keeps the avatar, so going back to all shows it again
      onClick: () => apply(RECENT_PATCH),
    },
  ];
  const items: DropdownMenuOption[] = [
    {
      type: "section",
      title: name,
      items: lists,
    },
    { type: "divider" },
    {
      label: t("settings.title"),
      icon: icon(Settings),
      onClick: onSettings,
    },
    ...(me.is_admin
      ? [
          {
            label: t("account.admin"),
            icon: icon(LayoutDashboard),
            href: "/admin",
          },
        ]
      : []),
    {
      label: t("account.signOut"),
      icon: icon(LogOut),
      onClick: signOut,
    },
  ];
  const late = useLateMenu("account");
  return (
    <DropdownMenu
      placement="below"
      alignment="end"
      // the default 300 px cap scrolled the admin's six rows at the page's root, up to 115 % on a wide window; a short
      // menu should show whole, and the viewport still bounds it (lib/menu-height)
      menuMaxHeight={MENU_MAX_HEIGHT}
      items={items}
      renderTrigger={(props) => (
        <AccountTrigger {...props} {...late} name={name} />
      )}
    />
  );
}
