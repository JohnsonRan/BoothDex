"use client";
// "My avatars": one row of the settings card whose detail is a Tokenizer (its documented use: build a set from a
// searchable source, the picks as removable tokens), as GitHub's repository topics and Steam's "Add a game" pick
// from a list rather than take free text. The source is /api/v1/avatars by name (the same lookup the filter rail's
// avatar field uses); focused empty, it offers the avatars with the most items. Each token and row leads with the
// avatar's picture, as the search field's avatar suggestions do (catalog/search/search-suggest.tsx).

import { Avatar } from "@astryxdesign/core/Avatar";
import { Token } from "@astryxdesign/core/Token";
import { Tokenizer } from "@astryxdesign/core/Tokenizer";
import {
  type SearchableItem,
  type SearchSource,
  TypeaheadItem,
} from "@astryxdesign/core/Typeahead";
import { UserCheck } from "lucide-react";
import { useMemo } from "react";
import { useAccount } from "@/components/account/session";
import { useUi } from "@/components/providers";
import { api } from "@/lib/api";
import { type Avatar as AvatarData, avatarName, imageSrc } from "@/lib/catalog";
import type { UiLang } from "@/lib/messages";
import { OWNED_MAX, saveOwned, useOwnedAvatars } from "@/lib/owned-avatars";
import { SettingsCard, SettingsRow } from "./rows";

type Row = SearchableItem<AvatarData>;

/** Avatar's box in an `sm` token, the size of the token's own glyphs (search-suggest.tsx AVATAR_TOKEN) */
const AVATAR_TOKEN = 16;
/** the avatars offered before anything is typed */
const BOOTSTRAP = 10;

const picture = (a: AvatarData) =>
  a.image_url ? imageSrc(a.image_url, "300x300_a2_g5") : undefined;

const rowOf = (a: AvatarData, ui: UiLang): Row => ({
  id: a.slug,
  label: avatarName(a, ui),
  auxiliaryData: a,
});

export function OwnedAvatarsPanel() {
  const { t, ui } = useUi();
  const { notify } = useAccount();
  const owned = useOwnedAvatars();
  const source = useMemo<SearchSource<Row>>(() => {
    const load = (query: string, limit: number) =>
      api<{ items: AvatarData[] }>(
        `/api/v1/avatars?q=${encodeURIComponent(query)}&per_page=${limit}`,
      ).then((r) => r.items.map((a) => rowOf(a, ui)));
    return {
      search: (query) => load(query, BOOTSTRAP),
      bootstrap: () => load("", BOOTSTRAP),
    };
  }, [ui]);

  return (
    <SettingsCard>
      <SettingsRow
        title={t("settings.owned")}
        icon={UserCheck}
        description={t("settings.ownedDesc", { count: OWNED_MAX })}
        detail={
          <Tokenizer<Row>
            label={t("settings.owned")}
            isLabelHidden
            placeholder={t("settings.ownedSearch")}
            searchSource={source}
            value={owned.map((a) => rowOf(a, ui))}
            onChange={(items) =>
              saveOwned(items.flatMap((i) => i.auxiliaryData ?? [])).catch(() =>
                notify("owned.saveFailed", "error"),
              )
            }
            maxEntries={OWNED_MAX}
            hasEntriesOnFocus
            emptySearchText={t("settings.ownedNone")}
            width="100%"
            renderItem={(item) => (
              <TypeaheadItem
                item={item}
                icon={
                  <Avatar
                    src={item.auxiliaryData && picture(item.auxiliaryData)}
                    name={item.label}
                    size="sm"
                    tooltip={false}
                  />
                }
              />
            )}
            renderToken={(item, onRemove) => (
              <Token
                label={item.label}
                onRemove={onRemove}
                icon={
                  <Avatar
                    src={item.auxiliaryData && picture(item.auxiliaryData)}
                    name={item.label}
                    size={AVATAR_TOKEN}
                    tooltip={false}
                  />
                }
              />
            )}
          />
        }
      />
    </SettingsCard>
  );
}
