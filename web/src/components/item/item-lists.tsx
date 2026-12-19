"use client";
// The bodies of the variations, avatars and tags sections (item-sections.tsx): block ListBasicList for the
// variations, Token chips for avatars and tags.

import { Avatar } from "@astryxdesign/core/Avatar";
import { Badge } from "@astryxdesign/core/Badge";
import { Button } from "@astryxdesign/core/Button";
import { Icon } from "@astryxdesign/core/Icon";
import { List, ListItem } from "@astryxdesign/core/List";
import { HStack, VStack } from "@astryxdesign/core/Stack";
import { Text } from "@astryxdesign/core/Text";
import { Token } from "@astryxdesign/core/Token";
import { VisuallyHidden } from "@astryxdesign/core/VisuallyHidden";
import { UserCheck } from "lucide-react";
import { useId, useState } from "react";
import { useFilterUrl } from "@/components/catalog/filter/filter-url";
import { useUi } from "@/components/providers";
import type { ItemResponse, LinkedAvatar } from "@/lib/api-types";
import {
  type Avatar as AvatarRecord,
  avatarName,
  avatarSlugs,
  imageSrc,
} from "@/lib/catalog";
import { useOwnedAvatars } from "@/lib/owned-avatars";
import type { ContentLang } from "@/lib/settings-core";
import { variationName, variationState } from "./item-data";
import { useItemOpener } from "./item-host";

// master: first 12 avatars, then "Show all n"
const AVATARS_SHOWN = 12;
// master: at most 40 Booth tags
const TAGS_SHOWN = 40;
// long variation lists scroll in place (master: max-h-72, 18rem)
const VARIATIONS_HEIGHT = "18rem";

type Money = (jpy: number | null) => string;

export function Variations({
  item,
  lang,
  money,
  shared,
  isCapped,
}: {
  item: ItemResponse;
  lang: ContentLang;
  money: Money;
  shared: number | null;
  isCapped: boolean;
}) {
  const { t } = useUi();
  return (
    <VStack
      // a scrolling region is reachable by keyboard (master: the list is focusable)
      tabIndex={isCapped ? 0 : undefined}
      role={isCapped ? "region" : undefined}
      aria-label={
        isCapped
          ? t("detail.variations", { n: item.variations.length })
          : undefined
      }
      style={
        isCapped
          ? {
              maxBlockSize: VARIATIONS_HEIGHT,
              overflowY: "auto",
              // no bar, as in the popup lists (globals.css); still scrolls by wheel, touch and keyboard
              scrollbarWidth: "none",
            }
          : undefined
      }
    >
      <List>
        {item.variations.map((v) => {
          const state = variationState(v.status);
          return (
            <ListItem
              key={v.id}
              label={
                variationName(item, v.name, lang) ||
                t("detail.defaultVariation")
              }
              isDisabled={state !== "available"}
              endContent={
                <HStack gap={2} vAlign="center">
                  {state !== "available" && (
                    <Badge
                      label={
                        state === "soldOut"
                          ? t("detail.soldOut")
                          : t("detail.unavailable")
                      }
                    />
                  )}
                  {shared == null && (
                    <Text type="body" weight="bold" hasTabularNumbers>
                      {money(v.price_jpy ?? 0)}
                    </Text>
                  )}
                </HStack>
              }
            />
          );
        })}
      </List>
    </VStack>
  );
}

/**
 * The avatar chips' order: the picked avatars the item fits first (as picked), then the owned ones (as registered),
 * then the rest, so what matters is not folded away; `picked` and `owned` hold the matching slugs in each group.
 */
export function orderFitAvatars(
  linked: LinkedAvatar[],
  pickedSlugs: string[],
  owned: AvatarRecord[],
): { avatars: LinkedAvatar[]; picked: Set<string>; owned: Set<string> } {
  const bySlug = new Map(linked.map((a) => [a.slug, a]));
  const picked = new Set(pickedSlugs.filter((s) => bySlug.has(s)));
  const ownedSet = new Set(
    owned.map((a) => a.slug).filter((s) => bySlug.has(s)),
  );
  const slugs = [...new Set([...picked, ...ownedSet])];
  const active = new Set(slugs);
  return {
    avatars: [
      ...slugs.map((s) => bySlug.get(s) as LinkedAvatar),
      ...linked.filter((a) => !active.has(a.slug)),
    ],
    picked,
    owned: ownedSet,
  };
}

/** Avatar chips: picking one filters by it and closes the dialog; the ones filtered by or owned are green with an icon and description. */
export function FitsAvatars({
  item,
  owned: ownedProp,
}: {
  item: ItemResponse;
  owned?: AvatarRecord[];
}) {
  const { t, ui } = useUi();
  const { filters, apply } = useFilterUrl();
  const { close } = useItemOpener();
  const hookOwned = useOwnedAvatars();
  const owned = ownedProp ?? hookOwned;
  const [all, setAll] = useState(false);
  const id = useId();
  const ownedId = `${id}-owned`;
  const pickedId = `${id}-picked`;
  const total = item.linked_avatars.length;
  const {
    avatars,
    picked,
    owned: ownedSet,
  } = orderFitAvatars(item.linked_avatars, avatarSlugs(filters.avatar), owned);
  const shown = all ? avatars : avatars.slice(0, AVATARS_SHOWN);
  return (
    <HStack gap={1} wrap="wrap" vAlign="center">
      {ownedSet.size > 0 && (
        <VisuallyHidden id={ownedId}>{t("detail.ownedAvatar")}</VisuallyHidden>
      )}
      {picked.size > 0 && (
        <VisuallyHidden id={pickedId}>
          {t("detail.activeAvatar")}
        </VisuallyHidden>
      )}
      {shown.map((a) => {
        const isOwned = ownedSet.has(a.slug);
        const isPicked = picked.has(a.slug);
        const isActive = isOwned || isPicked;
        return (
          <Token
            key={a.slug}
            label={avatarName(a, ui)}
            color={isActive ? "green" : "default"}
            icon={
              a.image_url ? (
                <Avatar
                  src={imageSrc(a.image_url)}
                  name={avatarName(a, ui)}
                  size="xsm"
                  tooltip={false}
                />
              ) : undefined
            }
            endContent={
              isActive ? (
                <>
                  {isOwned && <Icon icon={UserCheck} size="xsm" />}
                  {isPicked && <Icon icon="check" size="xsm" />}
                </>
              ) : undefined
            }
            aria-describedby={
              [isOwned && ownedId, isPicked && pickedId]
                .filter(Boolean)
                .join(" ") || undefined
            }
            onClick={() => close(() => apply({ avatar: a.slug }))}
          />
        );
      })}
      {total > AVATARS_SHOWN && (
        <Button
          label={all ? t("detail.less") : t("detail.allAvatars", { n: total })}
          variant="ghost"
          size="sm"
          aria-expanded={all}
          onClick={() => setAll((o) => !o)}
        />
      )}
    </HStack>
  );
}

/** Booth's own tags; one searches the catalogue for it. */
export function Tags({ tags }: { tags: string[] }) {
  const { apply } = useFilterUrl();
  const { close } = useItemOpener();
  return (
    <HStack gap={1} wrap="wrap">
      {tags.slice(0, TAGS_SHOWN).map((tag) => (
        <Token
          key={tag}
          label={tag}
          onClick={() => close(() => apply({ q: tag }))}
        />
      ))}
    </HStack>
  );
}
