"use client";
// The admin frame, from the Astryx page template shell-side-nav (@astryxdesign/cli assets/templates/pages/shell-side-nav/page.tsx:164-201):
// AppShell with a collapsible, resizable SideNav, its heading on top, the menu sections, and an account section
// in the footer. The template's conversation list becomes two titled groups (Operate, System); the footer holds
// the way back to the site and the site's own language and colour-mode controls. On phones AppShell turns the
// nav into a drawer behind its own top bar; the server renders that phone shell when the request comes from a
// phone, so the first paint does not show the desktop nav first.

import { AppShell } from "@astryxdesign/core/AppShell";
import {
  SideNav,
  SideNavHeading,
  SideNavItem,
  SideNavSection,
} from "@astryxdesign/core/SideNav";
import {
  ArrowLeft,
  LayoutDashboard,
  ListChecks,
  type LucideIcon,
  MessagesSquare,
  Settings,
  Users,
} from "lucide-react";
import { usePathname } from "next/navigation";
import { useLayoutEffect, useState } from "react";
import { ReauthDialog } from "@/components/account/reauth-dialog";
import {
  ColorModeToggle,
  LanguageMenu,
} from "@/components/frame/header-controls";
import { Logo } from "@/components/frame/logo";
import { adminReauth } from "@/lib/api";
import { type AdminKey, useAdminT } from "./messages";

type NavLink = { href: string; label: AdminKey; icon: LucideIcon };
const GROUPS: { title: AdminKey; links: NavLink[] }[] = [
  {
    title: "nav.operate",
    links: [
      { href: "/admin", label: "nav.overview", icon: LayoutDashboard },
      { href: "/admin/jobs", label: "nav.jobs", icon: ListChecks },
      { href: "/admin/users", label: "nav.users", icon: Users },
      {
        href: "/admin/guestbook",
        label: "nav.guestbook",
        icon: MessagesSquare,
      },
    ],
  },
  {
    title: "nav.system",
    links: [
      {
        href: "/admin/settings",
        label: "nav.settings",
        icon: Settings,
      },
    ],
  },
];

/** Whole-segment prefix match, so /admin/jobs/history keeps Crawler selected and /admin selects only itself. */
const isCurrent = (path: string, href: string) =>
  href === "/admin"
    ? path === href
    : path === href || path.startsWith(`${href}/`);

function AdminReauthHost() {
  const [onDone, setOnDone] = useState<((ok: boolean) => void) | null>(null);
  useLayoutEffect(() => {
    let pending: Promise<boolean> | undefined;
    adminReauth.open = () =>
      (pending ??= new Promise<boolean>((resolve) => {
        setOnDone(() => (ok: boolean) => {
          pending = undefined;
          setOnDone(null);
          resolve(ok);
        });
      }));
    return () => {
      adminReauth.open = () => Promise.resolve(false);
    };
  }, []);
  return onDone ? <ReauthDialog onDone={onDone} /> : null;
}

export function AdminShell({
  mobile,
  children,
}: {
  mobile: boolean;
  children: React.ReactNode;
}) {
  const t = useAdminT();
  const path = usePathname();
  return (
    <>
      <AppShell
        contentPadding={0}
        mobileNav={{ defaultIsMobile: mobile }}
        sideNav={
          <SideNav
            collapsible
            resizable={{ defaultWidth: 260, minWidth: 220, maxWidth: 360 }}
            header={
              <SideNavHeading
                heading={t("title")}
                // the mark itself, as in the site's top bar; NavIcon would paint an accent disc behind it
                icon={<Logo />}
                headingHref="/admin"
              />
            }
            footer={
              <SideNavSection title={t("nav.site")} isHeaderHidden>
                <SideNavItem label={t("nav.site")} icon={ArrowLeft} href="/" />
              </SideNavSection>
            }
            footerIcons={
              <>
                <LanguageMenu />
                <ColorModeToggle />
              </>
            }
          >
            {GROUPS.map((g) => (
              <SideNavSection key={g.title} title={t(g.title)}>
                {g.links.map((l) => (
                  <SideNavItem
                    key={l.href}
                    label={t(l.label)}
                    icon={l.icon}
                    href={l.href}
                    isSelected={isCurrent(path, l.href)}
                  />
                ))}
              </SideNavSection>
            ))}
          </SideNav>
        }
      >
        {children}
      </AppShell>
      <AdminReauthHost />
    </>
  );
}
