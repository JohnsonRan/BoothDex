"use client";
// Dialogs for adding, renaming, and confirming deletion of a passkey in Settings > Profile.

import { Text } from "@astryxdesign/core/Text";
import { TextInput } from "@astryxdesign/core/TextInput";
import { useRef, useState } from "react";
import { PasswordField } from "@/components/password-field";
import { useUi } from "@/components/providers";
import { useToast } from "@/components/toasts";
import { api, errorKey } from "@/lib/api";
import type { Ceremony, PasskeyItem } from "@/lib/api-types";
import { API_ERRORS, type MessageKey } from "@/lib/messages";
import { createPasskeyCredential, webauthnErrorName } from "@/lib/passkey";
import { FormDialog } from "./form-dialog";

const MAX_NAME = 64;

function nameProblem(value: string): MessageKey | undefined {
  const len = [...value.trim()].length;
  if (len === 0) return "account.required";
  if (len > MAX_NAME) return "passkey.nameLong";
  return undefined;
}

export function AddPasskeyDialog({
  needsPassword,
  onClose,
  onAdded,
}: {
  needsPassword: boolean;
  onClose: () => void;
  onAdded: () => void;
}) {
  const { t } = useUi();
  const toast = useToast();
  const nameRef = useRef<HTMLInputElement>(null);
  const pwRef = useRef<HTMLInputElement>(null);
  const [name, setName] = useState("");
  const [password, setPassword] = useState("");
  const [refusedPw, setRefusedPw] = useState<string>();
  const [checked, setChecked] = useState(false);
  const [busy, setBusy] = useState(false);

  const nErr = nameProblem(name);
  const pErr: MessageKey | undefined = !needsPassword
    ? undefined
    : !password
      ? "account.required"
      : password === refusedPw
        ? "error.password"
        : undefined;

  const submit = async () => {
    setChecked(true);
    if (nErr) {
      nameRef.current?.focus();
      return;
    }
    if (pErr) {
      pwRef.current?.focus();
      return;
    }
    setBusy(true);
    try {
      const ceremony = await api<Ceremony>("/api/v1/me/passkeys/options", {
        method: "POST",
        json: needsPassword ? { password } : {},
      });
      const credential = await createPasskeyCredential(ceremony.options);
      await api<PasskeyItem>("/api/v1/me/passkeys", {
        method: "POST",
        json: {
          challenge_id: ceremony.challenge_id,
          name: name.trim(),
          credential,
        },
      });
      toast({ body: t("passkey.added"), uniqueID: "passkeys" });
      onAdded();
    } catch (err) {
      const errName = webauthnErrorName(err);
      if (errName === "AbortError" || errName === "NotAllowedError") return;
      if (errName === "InvalidStateError") {
        toast({
          type: "error",
          body: t("passkey.exists"),
          uniqueID: "passkeys",
        });
        return;
      }
      if (errName === "NotSupportedError") {
        toast({
          type: "error",
          body: t("passkey.unsupportedAlg"),
          uniqueID: "passkeys",
        });
        return;
      }
      const key = errorKey(err, API_ERRORS, "passkey.failed");
      if (key === "error.password") {
        setRefusedPw(password);
        pwRef.current?.focus();
        return;
      }
      toast({ type: "error", body: t(key), uniqueID: "passkeys" });
    } finally {
      setBusy(false);
    }
  };

  return (
    <FormDialog
      title={t("passkey.addTitle")}
      subtitle={t(
        needsPassword ? "passkey.addDescPassword" : "passkey.addDescFresh",
      )}
      action={t("passkey.add")}
      isBusy={busy}
      onClose={onClose}
      onSubmit={submit}
    >
      <TextInput
        ref={nameRef}
        label={t("passkey.name")}
        placeholder={t("passkey.namePlaceholder")}
        htmlName="passkey_name"
        isRequired
        autoComplete="off"
        enterKeyHint={needsPassword ? "next" : "done"}
        value={name}
        onChange={setName}
        status={
          checked && nErr ? { type: "error", message: t(nErr) } : undefined
        }
      />
      {needsPassword && (
        <PasswordField
          ref={pwRef}
          label={t("profile.current")}
          htmlName="current-password"
          isRequired
          autoComplete="current-password"
          enterKeyHint="done"
          value={password}
          onChange={setPassword}
          status={
            checked && pErr ? { type: "error", message: t(pErr) } : undefined
          }
        />
      )}
    </FormDialog>
  );
}

export function RenamePasskeyDialog({
  item,
  onClose,
  onSaved,
}: {
  item: PasskeyItem;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { t } = useUi();
  const toast = useToast();
  const ref = useRef<HTMLInputElement>(null);
  const [name, setName] = useState(item.name);
  const [checked, setChecked] = useState(false);
  const [busy, setBusy] = useState(false);
  const err = nameProblem(name);

  const submit = async () => {
    setChecked(true);
    if (err) {
      ref.current?.focus();
      return;
    }
    setBusy(true);
    try {
      await api<PasskeyItem>(
        `/api/v1/me/passkeys/${encodeURIComponent(item.id)}`,
        { method: "PATCH", json: { name: name.trim() } },
      );
      toast({ body: t("passkey.renamed"), uniqueID: "passkeys" });
      onSaved();
    } catch (e) {
      toast({
        type: "error",
        body: t(errorKey(e, API_ERRORS, "error.failed")),
        uniqueID: "passkeys",
      });
    } finally {
      setBusy(false);
    }
  };

  return (
    <FormDialog
      title={t("passkey.renameTitle")}
      action={t("saved.save")}
      isBusy={busy}
      onClose={onClose}
      onSubmit={submit}
    >
      <TextInput
        ref={ref}
        label={t("passkey.name")}
        htmlName="passkey_name"
        isRequired
        autoComplete="off"
        enterKeyHint="done"
        value={name}
        onChange={setName}
        status={checked && err ? { type: "error", message: t(err) } : undefined}
      />
    </FormDialog>
  );
}

export function DeletePasskeyDialog({
  item,
  busy,
  onClose,
  onConfirm,
}: {
  item: PasskeyItem;
  busy: boolean;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const { t } = useUi();
  return (
    <FormDialog
      title={t("passkey.deleteTitle")}
      subtitle={t("passkey.deleteDesc", { name: item.name })}
      action={t("common.delete")}
      isDestructive
      isBusy={busy}
      onClose={onClose}
      onSubmit={onConfirm}
    >
      <Text type="supporting" color="secondary">
        {item.name}
      </Text>
    </FormDialog>
  );
}
