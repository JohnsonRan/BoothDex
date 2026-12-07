import { type Avatar, avatarSlugs } from "@/lib/catalog";
import { ownedFilter, picksOwned } from "@/lib/owned-avatars";
import type { Translate } from "@/lib/settings-core";

/**
 * The avatar Selector's options and value. It holds one value, so the owned avatars (the strip's "mine") are one
 * option, and another list of several, as a link may carry, is one more: neither reads as unset. One owned avatar is
 * its own option already: a second with its value would leave the Selector unable to tell which is chosen.
 */
export function avatarChoices(
  avatar: string,
  owned: Avatar[],
  avatars: [string, string][],
  t: Translate,
) {
  const mine = owned.length > 1 ? ownedFilter(owned) : "";
  const count = avatarSlugs(avatar).length;
  const several = count > 1 && !picksOwned(avatar, owned);
  return {
    options: [
      ...(mine ? [{ value: mine, label: t("strip.mine") }] : []),
      ...(several
        ? [{ value: avatar, label: t("filter.avatarCount", { count }) }]
        : []),
      ...(mine || several ? [{ type: "divider" as const }] : []),
      ...avatars.map(([value, label]) => ({ value, label })),
    ],
    value: mine && picksOwned(avatar, owned) ? mine : avatar,
  };
}
