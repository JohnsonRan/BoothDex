"use client";
// Parts of the info column beside the template's own: the avatar-fit Banner, the own-avatar and copy-link
// Buttons and the phones' footer bar (item-info.tsx).

import { Avatar } from "@astryxdesign/core/Avatar";
import { Banner } from "@astryxdesign/core/Banner";
import { Button } from "@astryxdesign/core/Button";
import { Icon } from "@astryxdesign/core/Icon";
import { IconButton } from "@astryxdesign/core/IconButton";
import { HStack, StackItem } from "@astryxdesign/core/Stack";
import { Text } from "@astryxdesign/core/Text";
import { useEffect, useRef, useState } from "react";
import { useAccount } from "@/components/account/session";
import { useFilterUrl } from "@/components/catalog/filter/filter-url";
import { useUi } from "@/components/providers";
import { useToast } from "@/components/toasts";
import { api } from "@/lib/api";
import type { ItemResponse } from "@/lib/api-types";
import {
  type Avatar as AvatarRecord,
  avatarName,
  avatarSlugs,
  imageSrc,
  priceOf,
} from "@/lib/catalog";
import { copyText } from "@/lib/clipboard";
import { OWNED_MAX, saveOwned, useOwnedAvatars } from "@/lib/owned-avatars";
import { formatPrice, type Rates } from "@/lib/settings-core";
import { boothUrl } from "./item-data";

/** Whether the item fits the avatar the visitor filters by (master's banner): fits, not checked yet, or not marked. */
export function AvatarFit({ item }: { item: ItemResponse }) {
  const { t, ui } = useUi();
  const { filters } = useFilterUrl();
  const picked = avatarSlugs(filters.avatar);
  // several picked (the owned avatars): only a fit is told, as the tiles' fit marks tell it
  const slug = picked.length === 1 ? picked[0] : "";
  const fits = item.linked_avatars.filter((a) => picked.includes(a.slug));
  const linked = fits[0];
  const [other, setOther] = useState<AvatarRecord | null>(null);
  useEffect(() => {
    if (!slug || linked) return;
    let live = true;
    // the same list the avatar strip shows (master browse.tsx:153)
    api<{ items: AvatarRecord[] }>("/api/v1/avatars?per_page=60")
      .then(
        (r) => live && setOther(r.items.find((a) => a.slug === slug) ?? null),
      )
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [slug, linked]);
  const avatar = linked ?? other;
  if (!picked.length || !avatar) return null;
  const name =
    avatarName(avatar, ui) + (fits.length > 1 ? ` +${fits.length - 1}` : "");
  return (
    <Banner
      status={linked ? "success" : item.needs_enrichment ? "info" : "warning"}
      title={
        linked
          ? t("detail.fits", { name })
          : item.needs_enrichment
            ? t("detail.notAnalysed", { name })
            : t("detail.notListed", { name })
      }
      icon={
        avatar.image_url ? (
          <Avatar
            src={imageSrc(avatar.image_url)}
            name={name}
            size="sm"
            shape="rounded"
            tooltip={false}
          />
        ) : undefined
      }
    />
  );
}

/**
 * For an avatar body: adds its avatar to the ones the visitor owns (settings/owned-avatars.tsx), or takes it out.
 * Absent for a body no item supports, which the avatar list leaves out and no filter would find items for.
 */
export function OwnAvatar({
  item,
  isIconOnly = false,
}: {
  item: ItemResponse;
  /** the phones' footer bar */
  isIconOnly?: boolean;
}) {
  const { t } = useUi();
  const { notify } = useAccount();
  const owned = useOwnedAvatars();
  const slug = item.supported ? item.avatar_slug : null;
  const [avatar, setAvatar] = useState<AvatarRecord | null>(null);
  useEffect(() => {
    if (!slug) return;
    let live = true;
    // the avatar list matches a slug among its names; the exact one is picked out
    api<{ items: AvatarRecord[] }>(
      `/api/v1/avatars?q=${encodeURIComponent(slug)}&per_page=100`,
    )
      .then(
        (r) => live && setAvatar(r.items.find((a) => a.slug === slug) ?? null),
      )
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [slug]);
  if (!slug || !avatar) return null;
  const own = owned.some((a) => a.slug === slug);
  const props = {
    label: t("detail.own"),
    size: "lg" as const,
    "aria-pressed": own,
    // a full list takes no more, but one already in it can still go
    isDisabled: !own && owned.length >= OWNED_MAX,
    icon: <Icon icon={own ? "site:ownedAvatars" : "site:ownAvatar"} />,
    onClick: () =>
      saveOwned(
        own ? owned.filter((a) => a.slug !== slug) : [...owned, avatar],
      ).catch(() => notify("owned.saveFailed", "error")),
  };
  return isIconOnly ? (
    <IconButton {...props} />
  ) : (
    <Button {...props} width="100%" />
  );
}

const COPY_RESET_MS = 2000;

/** Copies the Booth link and says so in a toast (master's CopyButton). */
export function CopyLink({ id }: { id: number }) {
  const { t } = useUi();
  const toast = useToast();
  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  return (
    <Button
      label={t("detail.copy")}
      size="lg"
      width="100%"
      icon={<Icon icon={copied ? "check" : "copy"} />}
      onClick={() =>
        copyText(boothUrl(id)).then(
          () => {
            setCopied(true);
            clearTimeout(timer.current);
            timer.current = setTimeout(() => setCopied(false), COPY_RESET_MS);
            toast({ body: t("detail.copied"), uniqueID: "copied" });
          },
          () =>
            toast({
              type: "error",
              body: t("detail.copyFailed"),
              uniqueID: "copied",
            }),
        )
      }
    />
  );
}

/** The phone footer: price, favourite, Buy on Booth (master's sticky bar, item-detail.tsx:650-669). */
export function PhoneBar({
  item,
  rates,
}: {
  item: ItemResponse;
  rates: Rates;
}) {
  const { t, settings } = useUi();
  return (
    <HStack gap={2} vAlign="center">
      <StackItem size="fill">
        <Text type="large" weight="bold" hasTabularNumbers>
          {formatPrice(priceOf(item), settings, rates, t)}
        </Text>
      </StackItem>
      <IconButton
        // answered by account/favourites.tsx, as the tiles' buttons are
        data-fav={String(item.id)}
        aria-pressed={false}
        label={t("fav.add")}
        size="lg"
        icon={<Icon icon="site:favourite" />}
      />
      <OwnAvatar item={item} isIconOnly />
      <Button
        label={t("detail.buy")}
        variant="primary"
        size="lg"
        href={boothUrl(item.id)}
        target="_blank"
        endContent={<Icon icon="externalLink" />}
      />
    </HStack>
  );
}
