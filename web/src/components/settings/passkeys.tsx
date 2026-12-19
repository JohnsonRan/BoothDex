"use client";
// Settings > Profile: Passkeys card (list, add, rename, delete) with authenticated `signalAllAcceptedCredentials`
// sync and step-up `ReauthDialog` for additional passkeys and admin passkey deletion.
// Hidden completely (zero `/api/v1/me/passkeys` requests) when `/api/v1/auth/registration` reports `passkeys: false`.

import { Banner } from "@astryxdesign/core/Banner";
import { Button } from "@astryxdesign/core/Button";
import { Spinner } from "@astryxdesign/core/Spinner";
import { HStack, VStack } from "@astryxdesign/core/Stack";
import { Text } from "@astryxdesign/core/Text";
import { Timestamp } from "@astryxdesign/core/Timestamp";
import { Token } from "@astryxdesign/core/Token";
import { Fingerprint } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { ReauthDialog } from "@/components/account/reauth-dialog";
import { useUi } from "@/components/providers";
import { useToast } from "@/components/toasts";
import { ApiError, api, errorKey } from "@/lib/api";
import type { PasskeyItem, PasskeyList, ReauthStatus } from "@/lib/api-types";
import { API_ERRORS } from "@/lib/messages";
import { hasWebAuthn, syncAcceptedCredentials } from "@/lib/passkey";
import {
  AddPasskeyDialog,
  DeletePasskeyDialog,
  RenamePasskeyDialog,
} from "./passkey-dialogs";
import { SettingsCard, SettingsRow } from "./rows";

const MAX_PASSKEYS = 20;

type Modal =
  | { kind: "add"; needsPassword: boolean }
  | { kind: "rename"; item: PasskeyItem }
  | { kind: "delete"; item: PasskeyItem }
  | { kind: "reauth"; next: () => void };

export function PasskeysSection() {
  const { t } = useUi();
  const toast = useToast();
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [list, setList] = useState<PasskeyList | null>(null);
  const [failed, setFailed] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [modal, setModal] = useState<Modal>();

  const load = useCallback(async () => {
    try {
      const data = await api<PasskeyList>("/api/v1/me/passkeys");
      setList(data);
      setFailed(false);
      void syncAcceptedCredentials(
        data.rp_id,
        data.user_id,
        data.items.map((item) => item.id),
      );
    } catch {
      setFailed(true);
    }
  }, []);

  useEffect(() => {
    let active = true;
    api<{ passkeys?: boolean }>("/api/v1/auth/registration").then(
      (r) => {
        if (!active) return;
        const on = r.passkeys === true;
        setEnabled(on);
        if (on) void load();
      },
      () => {
        if (active) setEnabled(false);
      },
    );
    return () => {
      active = false;
    };
  }, [load]);

  if (!enabled) return null;

  const notifyError = (e: unknown) =>
    toast({
      type: "error",
      body: t(errorKey(e, API_ERRORS, "error.failed")),
      uniqueID: "passkeys",
    });

  const beginAdd = async () => {
    if (!hasWebAuthn()) {
      toast({
        type: "error",
        body: t("passkey.unavailable"),
        uniqueID: "passkeys",
      });
      return;
    }
    try {
      const status = await api<ReauthStatus>("/api/v1/me/reauth");
      if (status.fresh) setModal({ kind: "add", needsPassword: false });
      else if (status.has_passkeys)
        setModal({
          kind: "reauth",
          next: () => setModal({ kind: "add", needsPassword: false }),
        });
      else setModal({ kind: "add", needsPassword: true });
    } catch (e) {
      notifyError(e);
    }
  };

  const deletePasskey = async (item: PasskeyItem, allowReauth: boolean) => {
    setDeleting(true);
    try {
      await api(`/api/v1/me/passkeys/${encodeURIComponent(item.id)}`, {
        method: "DELETE",
      });
      setModal(undefined);
      toast({ body: t("passkey.deleted"), uniqueID: "passkeys" });
      void load();
    } catch (e) {
      if (
        allowReauth &&
        e instanceof ApiError &&
        e.status === 403 &&
        e.code === "reauth_required"
      ) {
        setModal({
          kind: "reauth",
          next: () => void deletePasskey(item, false),
        });
        return;
      }
      notifyError(e);
    } finally {
      setDeleting(false);
    }
  };

  const count = list?.items.length ?? 0;

  return (
    <>
      <SettingsCard title={t("passkey.title")}>
        <SettingsRow
          title={t("passkey.title")}
          icon={Fingerprint}
          description={t("passkey.desc")}
          control={
            hasWebAuthn() ? (
              <Button
                label={t("passkey.add")}
                variant="secondary"
                size="sm"
                isDisabled={!list || count >= MAX_PASSKEYS}
                onClick={() => void beginAdd()}
              />
            ) : undefined
          }
        />
        {failed ? (
          <VStack padding={4}>
            <Banner status="error" title={t("passkey.loadFailed")} />
          </VStack>
        ) : !list ? (
          <VStack padding={4}>
            <Spinner label={t("passkey.title")} />
          </VStack>
        ) : list.items.length === 0 ? (
          <VStack padding={4}>
            <Text type="supporting" color="secondary">
              {t("passkey.empty")}
            </Text>
          </VStack>
        ) : (
          list.items.map((item) => (
            <SettingsRow
              key={item.id}
              title={item.name}
              icon={Fingerprint}
              description={
                <HStack gap={2} vAlign="center" wrap="wrap">
                  {item.backed_up && (
                    <Token size="sm" label={t("passkey.synced")} />
                  )}
                  <Text type="supporting" color="secondary">
                    {t("passkey.created")}{" "}
                    <Timestamp
                      value={item.created_at}
                      format="auto"
                      type="supporting"
                      color="secondary"
                    />
                    {" · "}
                    {item.last_used_at ? (
                      <>
                        {t("passkey.lastUsed")}{" "}
                        <Timestamp
                          value={item.last_used_at}
                          format="auto"
                          type="supporting"
                          color="secondary"
                        />
                      </>
                    ) : (
                      t("passkey.neverUsed")
                    )}
                  </Text>
                </HStack>
              }
              control={
                <HStack gap={1.5}>
                  <Button
                    label={`${t("passkey.rename")} ${item.name}`}
                    variant="secondary"
                    size="sm"
                    onClick={() => setModal({ kind: "rename", item })}
                  >
                    {t("passkey.rename")}
                  </Button>
                  <Button
                    label={`${t("common.delete")} ${item.name}`}
                    variant="destructive"
                    size="sm"
                    onClick={() => setModal({ kind: "delete", item })}
                  >
                    {t("common.delete")}
                  </Button>
                </HStack>
              }
            />
          ))
        )}
      </SettingsCard>
      {modal?.kind === "add" && (
        <AddPasskeyDialog
          needsPassword={modal.needsPassword}
          onClose={() => setModal(undefined)}
          onAdded={() => {
            setModal(undefined);
            void load();
          }}
        />
      )}
      {modal?.kind === "rename" && (
        <RenamePasskeyDialog
          item={modal.item}
          onClose={() => setModal(undefined)}
          onSaved={() => {
            setModal(undefined);
            void load();
          }}
        />
      )}
      {modal?.kind === "delete" && (
        <DeletePasskeyDialog
          item={modal.item}
          busy={deleting}
          onClose={() => setModal(undefined)}
          onConfirm={() => void deletePasskey(modal.item, true)}
        />
      )}
      {modal?.kind === "reauth" && (
        <ReauthDialog
          onDone={(ok) => {
            const next = modal.next;
            setModal(undefined);
            if (ok) next();
          }}
        />
      )}
    </>
  );
}
