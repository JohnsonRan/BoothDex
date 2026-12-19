"use client";
// Download of the current image (master's DownloadMenu): a ghost IconButton opening a DropdownMenu of formats, as
// the top bar's menus are built (header-controls.tsx); a failure is an error Toast.

import {
  DropdownMenu,
  DropdownMenuGroup,
  DropdownMenuItem,
} from "@astryxdesign/core/DropdownMenu";
import { Icon } from "@astryxdesign/core/Icon";
import { IconButton } from "@astryxdesign/core/IconButton";
import { Download as DownloadIcon } from "lucide-react";
import { useUi } from "@/components/providers";
import { useToast } from "@/components/toasts";
import type { ItemResponse } from "@/lib/api-types";
import { imgUrl } from "@/lib/catalog";
import { MENU_MAX_HEIGHT } from "@/lib/menu-height";
import {
  downloadFormats,
  downloadName,
  downloadUrl,
  type Format,
} from "./item-data";

/** The current image at full size, re-encoded by the image proxy (master's DownloadMenu). */
export function Download({
  item,
  index,
}: {
  item: ItemResponse;
  index: number;
}) {
  const { t } = useUi();
  const toast = useToast();
  const orig = imgUrl(item, index, "orig");
  if (!orig) return null;
  const save = async (format: Format) => {
    try {
      const res = await fetch(downloadUrl(orig, format));
      if (!res.ok) throw new Error(String(res.status));
      const a = document.createElement("a");
      a.href = URL.createObjectURL(await res.blob());
      a.download = downloadName(item.id, index, format);
      a.click();
      setTimeout(() => URL.revokeObjectURL(a.href), 10_000);
    } catch {
      toast({
        body: t("list.loadFailed"),
        type: "error",
        uniqueID: "download",
      });
    }
  };
  return (
    <DropdownMenu
      placement="below"
      alignment="start"
      menuMaxHeight={MENU_MAX_HEIGHT}
      renderTrigger={(props) => (
        <IconButton
          {...props}
          label={t("detail.download")}
          tooltip={t("detail.download")}
          variant="ghost"
          icon={<Icon icon={DownloadIcon} size="sm" />}
        />
      )}
    >
      <DropdownMenuGroup title={t("detail.download")}>
        {downloadFormats(orig).map((f) => (
          <DropdownMenuItem
            key={f}
            label={t("detail.downloadAs", { format: f.toUpperCase() })}
            onClick={() => save(f)}
          />
        ))}
      </DropdownMenuGroup>
    </DropdownMenu>
  );
}
