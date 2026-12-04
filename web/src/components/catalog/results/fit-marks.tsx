"use client";
// Names the fit mark of every tile whose item fits one of the visitor's own avatars (lib/owned-avatars.ts). The
// tiles are server markup carrying `data-fits` (item-tile.tsx), so one pass sets `data-fit` (the name drawn,
// app/catalog.css .tile-fit) and the mark's accessible name, as account/favourites.tsx marks its buttons; tiles
// added later are marked as they arrive. A tile that fits several owned avatars names the first registered and a count.

import { useEffect } from "react";
import { useUi } from "@/components/providers";
import { type Avatar, avatarName } from "@/lib/catalog";
import type { UiLang } from "@/lib/messages";
import { useOwnedAvatars } from "@/lib/owned-avatars";
import type { Translate } from "@/lib/settings-core";

type Mark = Pick<
  HTMLElement,
  "dataset" | "getAttribute" | "setAttribute" | "removeAttribute"
>;

/** Names one tile's mark from the owned avatars its item fits (`data-fits`), or clears it. */
export function markFit(el: Mark, owned: Avatar[], ui: UiLang, t: Translate) {
  const slugs = new Set((el.dataset.fits ?? "").split(" "));
  // in the order the visitor registered them
  const fits = owned
    .filter((a) => slugs.has(a.slug))
    .map((a) => avatarName(a, ui));
  const name = fits.length
    ? fits.length > 1
      ? `${fits[0]} +${fits.length - 1}`
      : fits[0]
    : undefined;
  // the label names every fit, in the interface language, so it can change while the drawn name stays
  const label = name && t("tile.fits", { name: fits.join(", ") });
  if (
    el.dataset.fit === name &&
    (el.getAttribute("aria-label") ?? undefined) === label
  )
    return;
  if (name && label) {
    el.dataset.fit = name;
    el.setAttribute("aria-label", label);
  } else {
    delete el.dataset.fit;
    el.removeAttribute("aria-label");
  }
}

export function FitMarks() {
  const { t, ui } = useUi();
  const owned = useOwnedAvatars();

  useEffect(() => {
    const mark = () => {
      for (const el of document.querySelectorAll<HTMLElement>("[data-fits]"))
        markFit(el, owned, ui, t);
    };
    mark();
    if (!owned.length) return;
    // one pass per frame however many nodes a render adds
    let frame = 0;
    const later = new MutationObserver(() => {
      if (!frame)
        frame = requestAnimationFrame(() => {
          frame = 0;
          mark();
        });
    });
    later.observe(document.body, { childList: true, subtree: true });
    return () => {
      later.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [owned, ui, t]);

  return null;
}
