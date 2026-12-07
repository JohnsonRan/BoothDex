"use client";
// Shared step-up re-authentication dialog (security review H4) used by the admin console (via `adminReauth` in
// lib/api.ts) and Settings > Profile (for adding a second+ passkey or admin passkey deletion).
// Always queries `GET /api/v1/me/reauth` on open so enrolled accounts on unsupported/IP-literal origins never see a
// password fallback and instead get recovery instructions.

import { Banner } from "@astryxdesign/core/Banner";
import { Button } from "@astryxdesign/core/Button";
import { Dialog, DialogHeader } from "@astryxdesign/core/Dialog";
import {
  HStack,
  Layout,
  LayoutContent,
  LayoutFooter,
} from "@astryxdesign/core/Layout";
import { Spinner } from "@astryxdesign/core/Spinner";
import { VStack } from "@astryxdesign/core/Stack";
import { useEffect, useId, useRef, useState } from "react";
import { PasswordField } from "@/components/password-field";
import { useUi } from "@/components/providers";
import { useToast } from "@/components/toasts";
import { ApiError, api, errorKey } from "@/lib/api";
import type { Ceremony, ReauthStatus } from "@/lib/api-types";
import { API_ERRORS, type MessageKey } from "@/lib/messages";
import {
  getPasskeyAssertion,
  hasWebAuthn,
  webauthnErrorName,
} from "@/lib/passkey";

export function ReauthDialog({
  onDone,
}: {
  /** Called with `true` once the session rotated with fresh step-up, `false` when cancelled/closed. */
  onDone: (verified: boolean) => void;
}) {
  const { t } = useUi();
  const toast = useToast();
  const formId = useId();
  const [status, setStatus] = useState<ReauthStatus | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);
  const [password, setPassword] = useState("");
  const [refused, setRefused] = useState<string>();
  const [checked, setChecked] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<MessageKey | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const abortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    let active = true;
    api<ReauthStatus>("/api/v1/me/reauth").then(
      (r) => {
        if (!active) return;
        if (r.fresh) {
          onDone(true);
          return;
        }
        setStatus(r);
      },
      () => {
        if (active) setLoadFailed(true);
      },
    );
    return () => {
      active = false;
      abortRef.current?.abort();
    };
  }, [onDone]);

  const close = () => {
    abortRef.current?.abort();
    onDone(false);
  };

  const verifyPasskey = async () => {
    if (busy) return;
    if (!hasWebAuthn()) {
      setError("passkey.unavailable");
      return;
    }
    abortRef.current?.abort();
    const ac = new AbortController();
    abortRef.current = ac;
    setBusy(true);
    setError(null);
    try {
      const ceremony = await api<Ceremony>("/api/v1/me/reauth/options", {
        method: "POST",
      });
      if (ac.signal.aborted) return;
      const credential = await getPasskeyAssertion(ceremony.options, {
        signal: ac.signal,
      });
      if (ac.signal.aborted) return;
      await api<ReauthStatus>("/api/v1/me/reauth", {
        method: "POST",
        json: { challenge_id: ceremony.challenge_id, credential },
      });
      toast({ body: t("reauth.done"), uniqueID: "reauth" });
      onDone(true);
    } catch (err) {
      const name = webauthnErrorName(err);
      if (name === "AbortError" || name === "NotAllowedError") return;
      if (name === "NotSupportedError") {
        setError("passkey.unsupportedAlg");
        return;
      }
      setError(errorKey(err, API_ERRORS, "passkey.failed"));
    } finally {
      setBusy(false);
    }
  };

  const passwordProblem: MessageKey | undefined = !password
    ? "account.required"
    : password === refused
      ? "error.password"
      : undefined;

  const verifyPassword = async () => {
    if (busy) return;
    setChecked(true);
    if (passwordProblem) {
      inputRef.current?.focus();
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await api<ReauthStatus>("/api/v1/me/reauth/password", {
        method: "POST",
        json: { password },
      });
      toast({ body: t("reauth.done"), uniqueID: "reauth" });
      onDone(true);
    } catch (err) {
      if (err instanceof ApiError && err.code === "passkey_reauth_required") {
        // Account enrolled a passkey concurrently; refresh authoritative status
        api<ReauthStatus>("/api/v1/me/reauth").then(setStatus, () => {});
        setError("reauth.passkeyRequired");
        return;
      }
      const key = errorKey(err, API_ERRORS, "error.failed");
      if (key === "error.password") {
        setRefused(password);
        inputRef.current?.focus();
        return;
      }
      setError(key);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog isOpen onOpenChange={close} purpose="form" width={480}>
      <Layout
        contentWidth="none"
        header={
          <DialogHeader
            title={t("reauth.title")}
            subtitle={t("reauth.desc")}
            onOpenChange={close}
          />
        }
        content={
          <LayoutContent>
            <VStack gap={3} hAlign="stretch">
              {loadFailed ? (
                <Banner status="error" title={t("error.failed")} />
              ) : !status ? (
                <Spinner label={t("reauth.title")} />
              ) : status.method === "unavailable" ? (
                <Banner
                  status="warning"
                  title={t("reauth.unavailableTitle")}
                  description={t("reauth.unavailableDesc")}
                />
              ) : status.method === "passkey" ? (
                <VStack gap={3} hAlign="stretch">
                  {error && <Banner status="error" title={t(error)} />}
                </VStack>
              ) : (
                <form
                  id={formId}
                  noValidate
                  onSubmit={(e) => {
                    e.preventDefault();
                    verifyPassword();
                  }}
                >
                  <VStack gap={3} hAlign="stretch">
                    {error && <Banner status="error" title={t(error)} />}
                    <PasswordField
                      ref={inputRef}
                      label={t("account.password")}
                      htmlName="current-password"
                      isRequired
                      isReadOnly={busy}
                      autoComplete="current-password"
                      enterKeyHint="done"
                      value={password}
                      onChange={setPassword}
                      status={
                        checked && passwordProblem
                          ? { type: "error", message: t(passwordProblem) }
                          : undefined
                      }
                    />
                  </VStack>
                </form>
              )}
            </VStack>
          </LayoutContent>
        }
        footer={
          <LayoutFooter>
            <HStack gap={2} hAlign="end">
              <Button
                label={t("common.cancel")}
                variant="secondary"
                onClick={close}
              />
              {status?.method === "passkey" && (
                <Button
                  label={t("reauth.verifyPasskey")}
                  variant="primary"
                  isLoading={busy}
                  onClick={verifyPasskey}
                />
              )}
              {status?.method === "password" && (
                <Button
                  type="submit"
                  form={formId}
                  label={t("reauth.verifyPassword")}
                  variant="primary"
                  isLoading={busy}
                />
              )}
            </HStack>
          </LayoutFooter>
        }
      />
    </Dialog>
  );
}
