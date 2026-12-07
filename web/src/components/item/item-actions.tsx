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

type Fit =
  | { kind: "fit"; avatar: AvatarRecord; extra: number }
  | { kind: "miss"; avatar: AvatarRecord }
  | { kind: "lookup"; slug: string }
  | null;

/**
 * What the banner says. With avatars picked: the item's fit with the first of them (the picked order), else the
 * single picked avatar not fitted, known from the owned list or to be looked up; several picked and none fitted
 * tell nothing, as the tiles' fit marks do. With none picked: the same for the owned avatars (the order
 * registered), for an item that is fitted to avatars and not an avatar body; one owned avatar is also named when
 * it does not fit.
 */
export function resolveAvatarFit(
  item: ItemResponse,
  pickedSlugs: string[],
  owned: AvatarRecord[],
): Fit {
  if (pickedSlugs.length) {
    const unique = [...new Set(pickedSlugs)];
    const bySlug = new Map(item.linked_avatars.map((a) => [a.slug, a]));
    const fits = unique.flatMap((s) => bySlug.get(s) ?? []);
    if (fits.length)
      return { kind: "fit", avatar: fits[0], extra: fits.length - 1 };
    if (unique.length > 1) return null;
    const known = owned.find((a) => a.slug === unique[0]);
    return known
      ? { kind: "miss", avatar: known }
      : { kind: "lookup", slug: unique[0] };
  }
  if (!owned.length || item.avatar_slug) return null;
  const hits = new Map(item.linked_avatars.map((a) => [a.slug, a]));
  const ownedFits = owned.flatMap((a) => {
    const hit = hits.get(a.slug);
    return hit ? [{ ...hit, image_url: hit.image_url ?? a.image_url }] : [];
  });
  if (ownedFits.length)
    return { kind: "fit", avatar: ownedFits[0], extra: ownedFits.length - 1 };
  return owned.length === 1 && item.linked_avatars.length
    ? { kind: "miss", avatar: owned[0] }
    : null;
}

/** Whether the item fits the avatar the visitor filters by or owns (master's banner): fits, not checked yet, or not marked. */
export function AvatarFit({ item }: { item: ItemResponse }) {
  const { t, ui } = useUi();
  const { filters } = useFilterUrl();
  const owned = useOwnedAvatars();
  const resolved = resolveAvatarFit(item, avatarSlugs(filters.avatar), owned);
  const lookup = resolved?.kind === "lookup" ? resolved.slug : "";
  const [other, setOther] = useState<AvatarRecord | null>(null);
  useEffect(() => {
    if (!lookup) return;
    let live = true;
    // the same list the avatar strip shows (master browse.tsx:153)
    api<{ items: AvatarRecord[] }>("/api/v1/avatars?per_page=60")
      .then(
        (r) => live && setOther(r.items.find((a) => a.slug === lookup) ?? null),
      )
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [lookup]);
  const avatar =
    resolved?.kind === "lookup"
      ? other?.slug === lookup
        ? other
        : null
      : resolved?.avatar;
  if (!resolved || !avatar) return null;
  const fit = resolved.kind === "fit";
  const name =
    avatarName(avatar, ui) +
    (resolved.kind === "fit" && resolved.extra ? ` +${resolved.extra}` : "");
  return (
    <Banner
      status={fit ? "success" : item.needs_enrichment ? "info" : "warning"}
      title={
        fit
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
