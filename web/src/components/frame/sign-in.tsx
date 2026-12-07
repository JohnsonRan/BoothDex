"use client";
// Sign in and create an account, adapted from the Astryx page template login-card (@astryxdesign/cli assets/templates/pages/login-card):
// its heading and description (page.tsx:104-107), large fields, a full-width primary button; inside a Dialog the
// centring frame and the card are dropped. The heading and description are the Dialog's DialogHeader, as the dialog
// block DialogWithSubtitle (@astryxdesign/cli assets/templates/blocks/DialogWithSubtitle.tsx:21-27) has them, with its
// close button. Tabs switch between the two forms; sign-in keeps the session (`keep: true`); errors arrive as a toast.
// When the server advertises `passkeys: true` in `/api/v1/auth/registration`, sign-in offers a secondary passkey
// button (whenever `window.PublicKeyCredential` exists) and arms Conditional UI autofill (when
// `capabilities.conditionalGet === true`). Password submit, explicit passkey click, and Conditional UI share one
// `createSubmitFlight` so at most one cookie-setting POST is ever in flight and pending WebAuthn calls abort cleanly.

import { Button } from "@astryxdesign/core/Button";
import { Dialog, DialogHeader } from "@astryxdesign/core/Dialog";
import { Layout, LayoutContent } from "@astryxdesign/core/Layout";
import { Link } from "@astryxdesign/core/Link";
import { HStack, VStack } from "@astryxdesign/core/Stack";
import { Tab, TabList } from "@astryxdesign/core/TabList";
import { Text } from "@astryxdesign/core/Text";
import { TextInput } from "@astryxdesign/core/TextInput";
import {
  type Ref,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import { useLegalDialog } from "@/components/legal/legal-dialog";
import { PasswordField } from "@/components/password-field";
import { useUi } from "@/components/providers";
import { useToast } from "@/components/toasts";
import {
  useVerificationT,
  verificationRefused,
} from "@/components/verification/messages";
import { VerificationField } from "@/components/verification/verification-field";
import { ApiError, api, errorKey } from "@/lib/api";
import type { Ceremony } from "@/lib/api-types";
import { API_ERRORS, type MessageKey } from "@/lib/messages";
import {
  getPasskeyAssertion,
  hasWebAuthn,
  supportsConditionalGet,
  webauthnErrorName,
} from "@/lib/passkey";
import { rich } from "@/lib/rich";
import { type TurnstileState, useTurnstile } from "@/lib/turnstile";
import {
  askRegistration,
  createSubmitFlight,
  type Registration,
  tokenFor,
  waitForAnswer,
} from "./sign-in-gate";

type Mode = "login" | "register";
type Field = "login" | "password" | "display_name" | "username" | "email";
const FIELDS: Record<Mode, Field[]> = {
  login: ["login", "password"],
  register: ["display_name", "username", "email", "password"],
};

/** The first rule a value breaks, as a message key; master enforced the same through input attributes. */
function problem(mode: Mode, field: Field, v: string): MessageKey | undefined {
  if (!v.trim()) return "account.required";
  if (mode === "login") return undefined;
  if (field === "username" && !/^[A-Za-z0-9_]{3,24}$/.test(v))
    return "account.usernameRule";
  // the server's valid_email: printable ASCII only, so space, control characters and non-ASCII are refused
  if (field === "email" && /[^!-~]/.test(v)) return "account.emailAscii";
  if (field === "email" && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(v))
    return "account.emailInvalid";
  if (field === "password" && v.length < 10) return "account.passwordShort";
}

/** the actions the API checks the token for (crates/api/src/account/sign_in.rs) */
const ACTION: Record<Mode, string> = { login: "sign-in", register: "register" };

type VerificationHandle = TurnstileState & { siteKey: string };

/** The widget for a site key; the dialog reads its state through `handle` when it submits. */
function Verification({
  siteKey,
  action,
  handle,
}: {
  siteKey: string;
  action: string;
  handle: Ref<VerificationHandle>;
}) {
  const verification = useTurnstile(siteKey, action);
  useImperativeHandle(handle, () => ({ ...verification, siteKey }));
  return <VerificationField verification={verification} />;
}

const INPUT: Record<
  Field,
  { label: MessageKey; type?: "password" | "email"; auto?: string }
> = {
  login: { label: "account.login", auto: "username webauthn" },
  password: { label: "account.password", type: "password" },
  display_name: { label: "account.displayName", auto: "nickname" },
  username: { label: "account.username", auto: "username" },
  email: { label: "account.email", type: "email", auto: "email" },
};

export function SignInDialog({
  isOpen,
  onOpenChange,
  onSignedIn,
  gate,
}: {
  isOpen: boolean;
  onOpenChange: (open: boolean) => void;
  onSignedIn: () => void;
  /** sign-in only, under this heading (the admin gate); otherwise sign in or register under the site's */
  gate?: { title: string; description: string };
}) {
  const { t } = useUi();
  const vt = useVerificationT();
  const toast = useToast();
  const legal = useLegalDialog();
  const [mode, setMode] = useState<Mode>("login");
  const [values, setValues] = useState<Partial<Record<Field, string>>>({});
  const [checked, setChecked] = useState(false);
  const [busy, setBusy] = useState(false);
  const [passkeyBusy, setPasskeyBusy] = useState(false);
  const [canRegister, setCanRegister] = useState(true);
  const [siteKey, setSiteKey] = useState<string | null>(null);
  const [passkeysEnabled, setPasskeysEnabled] = useState(false);
  const [rearmTick, setRearmTick] = useState(0);
  const refs = useRef<Partial<Record<Field, HTMLInputElement | null>>>({});
  const verification = useRef<VerificationHandle>(null);
  const passkeyAbort = useRef<AbortController | null>(null);
  const value = (f: Field) => values[f] ?? "";
  // this open's registration answer, which a submit waits for; the opens so far; and the single-flight controller
  const answer = useRef<Promise<Registration | null>>(Promise.resolve(null));
  const opens = useRef(0);
  const flight = useRef(createSubmitFlight());

  const abortPasskey = () => {
    passkeyAbort.current?.abort();
    passkeyAbort.current = null;
  };

  const apply = (a: Registration | null) => {
    // unknown: keep offering registration, without the widget or passkeys
    setSiteKey(a?.site_key ?? null);
    setCanRegister(a?.open ?? true);
    setPasskeysEnabled(a?.passkeys === true);
    if (a && !a.open) setMode("login");
  };
  const ask = () => {
    const open = opens.current;
    const p = askRegistration(() =>
      api<Registration>("/api/v1/auth/registration"),
    );
    answer.current = p;
    p.then((a) => opens.current === open && apply(a));
    return p;
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: asked once per open; ask only sets state
  useEffect(() => {
    opens.current++;
    abortPasskey();
    if (!isOpen) {
      setSiteKey(null);
      setPasskeysEnabled(false);
      return;
    }
    ask();
  }, [isOpen]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: renumbered on each change of either
  useEffect(() => {
    abortPasskey();
    setBusy(flight.current.onFormChange());
    if (isOpen && mode === "login") {
      // focus the login input when the dedicated sign-in form opens so Conditional UI autofill surfaces cleanly
      queueMicrotask(() => refs.current.login?.focus());
    }
  }, [isOpen, mode]);

  const finishPasskeyLogin = async (
    challengeId: string,
    credential: Record<string, unknown>,
    attempt: NonNullable<ReturnType<typeof flight.current.begin>>,
  ) => {
    if (!attempt.enterPost()) return;
    try {
      await api("/api/v1/auth/passkey/login", {
        method: "POST",
        json: { challenge_id: challengeId, credential, keep: true },
      });
      toast({ body: t("account.signedIn"), uniqueID: "auth" });
      setValues({});
      setChecked(false);
      onSignedIn();
    } catch (err) {
      if (!attempt.still()) return;
      const key =
        err instanceof ApiError && err.code === "bad_credentials"
          ? "passkey.failed"
          : errorKey(err, API_ERRORS, "passkey.failed");
      toast({ type: "error", body: t(key), uniqueID: "auth" });
    }
  };

  // Conditional UI autofill: armed strictly when the server enables passkeys and `capabilities.conditionalGet === true`.
  // biome-ignore lint/correctness/useExhaustiveDependencies: re-armed only on open/mode/passkeys/rearmTick changes
  useEffect(() => {
    if (!isOpen || mode !== "login" || !passkeysEnabled || !hasWebAuthn()) {
      return;
    }
    const open = opens.current;
    const ac = new AbortController();
    passkeyAbort.current = ac;
    (async () => {
      if (!(await supportsConditionalGet())) return;
      if (ac.signal.aborted || opens.current !== open) return;
      let ceremony: Ceremony;
      try {
        ceremony = await api<Ceremony>("/api/v1/auth/passkey/options", {
          method: "POST",
          signal: ac.signal,
        });
      } catch {
        return;
      }
      if (ac.signal.aborted || opens.current !== open) return;
      let credential: Record<string, unknown>;
      try {
        credential = await getPasskeyAssertion(ceremony.options, {
          mediation: "conditional",
          signal: ac.signal,
        });
      } catch (err) {
        const name = webauthnErrorName(err);
        if (name === "AbortError" || name === "NotAllowedError") return;
        return;
      }
      if (ac.signal.aborted || opens.current !== open) return;
      const attempt = flight.current.begin();
      if (!attempt) return;
      setBusy(true);
      setPasskeyBusy(true);
      try {
        await finishPasskeyLogin(ceremony.challenge_id, credential, attempt);
      } finally {
        setPasskeyBusy(false);
        if (attempt.finish()) setBusy(false);
      }
    })();
    return () => {
      ac.abort();
      if (passkeyAbort.current === ac) passkeyAbort.current = null;
    };
  }, [isOpen, mode, passkeysEnabled, rearmTick]);

  const errorOf = (f: Field) =>
    checked ? problem(mode, f, value(f)) : undefined;

  const submit = async () => {
    if (flight.current.busy()) return;
    abortPasskey();
    setChecked(true);
    const bad = FIELDS[mode].find((f) => problem(mode, f, value(f)));
    if (bad) {
      refs.current[bad]?.focus();
      return;
    }
    const attempt = flight.current.begin();
    if (!attempt) return;
    setBusy(true);
    try {
      const waited = await waitForAnswer({
        pending: answer.current,
        ask,
        still: attempt.still,
      });
      if (waited === "cancelled" || !attempt.still()) return;
      if (mode === "register" && waited.answer?.open === false) {
        toast({
          type: "error",
          body: t("error.registrationClosed"),
          uniqueID: "auth",
        });
        return;
      }
      const widget = verification.current;
      const token = tokenFor(waited.answer, widget);
      if (token === "required") {
        toast({ type: "error", body: vt("required"), uniqueID: "auth" });
        return;
      }
      if (!attempt.enterPost()) return;
      try {
        await api(
          mode === "login" ? "/api/v1/auth/login" : "/api/v1/auth/register",
          {
            method: "POST",
            json: {
              ...Object.fromEntries(FIELDS[mode].map((f) => [f, value(f)])),
              keep: true,
              token,
            },
          },
        );
        toast({ body: t("account.signedIn"), uniqueID: "auth" });
        setValues({});
        setChecked(false);
        onSignedIn();
      } catch (err) {
        if (!attempt.still()) return;
        toast({
          type: "error",
          body: verificationRefused(err)
            ? vt("refused")
            : t(errorKey(err, API_ERRORS, "error.failed")),
          uniqueID: "auth",
        });
      } finally {
        if (attempt.still()) widget?.reset();
      }
    } finally {
      if (attempt.finish()) setBusy(false);
    }
  };

  const signInWithPasskey = async () => {
    if (flight.current.busy()) return;
    abortPasskey();
    const attempt = flight.current.begin();
    if (!attempt) return;
    const ac = new AbortController();
    passkeyAbort.current = ac;
    setBusy(true);
    setPasskeyBusy(true);
    let cancelled = false;
    try {
      const ceremony = await api<Ceremony>("/api/v1/auth/passkey/options", {
        method: "POST",
        signal: ac.signal,
      });
      if (!attempt.still()) return;
      const credential = await getPasskeyAssertion(ceremony.options, {
        signal: ac.signal,
      });
      if (!attempt.still()) return;
      await finishPasskeyLogin(ceremony.challenge_id, credential, attempt);
    } catch (err) {
      const name = webauthnErrorName(err);
      if (name === "AbortError" || name === "NotAllowedError") {
        cancelled = true;
      } else if (attempt.still()) {
        toast({
          type: "error",
          body: t(
            name === "NotSupportedError"
              ? "passkey.unsupportedAlg"
              : errorKey(err, API_ERRORS, "passkey.failed"),
          ),
          uniqueID: "auth",
        });
      }
    } finally {
      if (passkeyAbort.current === ac) passkeyAbort.current = null;
      const stillOpen = attempt.still();
      setPasskeyBusy(false);
      if (attempt.finish()) setBusy(false);
      if (cancelled && stillOpen) {
        setRearmTick((n) => n + 1);
      }
    }
  };

  const label = mode === "login" ? t("account.signIn") : t("account.register");
  const showPasskeyButton =
    mode === "login" && passkeysEnabled && hasWebAuthn();
  return (
    <>
      <Dialog isOpen={isOpen} onOpenChange={onOpenChange} purpose="form">
        <Layout
          header={
            <DialogHeader
              title={gate?.title ?? t("account.title")}
              subtitle={gate?.description ?? t("account.desc")}
              onOpenChange={onOpenChange}
            />
          }
          content={
            <LayoutContent>
              <VStack gap={4} hAlign="stretch">
                {!gate && canRegister && (
                  <TabList
                    value={mode}
                    onChange={(v) => {
                      setMode(v as Mode);
                      setChecked(false);
                    }}
                    layout="fill"
                    role="tablist"
                  >
                    <Tab value="login" label={t("account.signIn")} />
                    <Tab value="register" label={t("account.register")} />
                  </TabList>
                )}
                {/* a form, so Enter submits and password managers recognise it */}
                <form
                  noValidate
                  onSubmit={(e) => {
                    e.preventDefault();
                    submit();
                  }}
                >
                  <VStack gap={4} hAlign="stretch">
                    <VStack gap={3}>
                      {FIELDS[mode].map((f, i) => {
                        const { label: name, type, auto } = INPUT[f];
                        const error = errorOf(f);
                        const status = error
                          ? { type: "error" as const, message: t(error) }
                          : undefined;
                        const enterKeyHint =
                          i < FIELDS[mode].length - 1 ? "next" : "done";
                        const setRef = (el: HTMLInputElement | null) => {
                          refs.current[f] = el;
                        };
                        if (f === "password") {
                          return (
                            <PasswordField
                              key={`${mode}-${f}`}
                              ref={setRef}
                              label={t(name)}
                              htmlName={f}
                              description={
                                mode === "register"
                                  ? t("account.passwordShort")
                                  : undefined
                              }
                              autoComplete={
                                mode === "login"
                                  ? "current-password"
                                  : "new-password"
                              }
                              enterKeyHint={enterKeyHint}
                              isRequired
                              isReadOnly={busy}
                              size="lg"
                              value={value(f)}
                              onChange={(v: string) =>
                                setValues((s) => ({ ...s, [f]: v }))
                              }
                              status={status}
                            />
                          );
                        }
                        const identifier =
                          f === "login" || f === "username" || f === "email";
                        return (
                          <TextInput
                            key={`${mode}-${f}`}
                            ref={setRef}
                            label={t(name)}
                            htmlName={f}
                            isRequired
                            isReadOnly={busy}
                            description={
                              f === "username" && mode === "register"
                                ? t("account.usernameRule")
                                : undefined
                            }
                            type={type}
                            autoComplete={auto}
                            enterKeyHint={enterKeyHint}
                            hasSpellCheck={identifier ? false : undefined}
                            hasAutoCorrect={identifier ? false : undefined}
                            autoCapitalize={identifier ? "none" : undefined}
                            value={value(f)}
                            onChange={(v: string) =>
                              setValues((s) => ({ ...s, [f]: v }))
                            }
                            size="lg"
                            status={status}
                          />
                        );
                      })}
                    </VStack>
                    {isOpen && siteKey && (
                      <Verification
                        key={`${siteKey}:${ACTION[mode]}`}
                        siteKey={siteKey}
                        action={ACTION[mode]}
                        handle={verification}
                      />
                    )}
                    <VStack gap={2} hAlign="stretch">
                      <HStack>
                        <Button
                          type="submit"
                          label={label}
                          variant="primary"
                          size="lg"
                          width="100%"
                          isLoading={busy && !passkeyBusy}
                          isDisabled={busy}
                        />
                      </HStack>
                      {showPasskeyButton && (
                        <HStack>
                          <Button
                            type="button"
                            label={t("passkey.signIn")}
                            variant="secondary"
                            size="lg"
                            width="100%"
                            isLoading={passkeyBusy}
                            isDisabled={busy}
                            onClick={signInWithPasskey}
                          />
                        </HStack>
                      )}
                    </VStack>
                    {mode === "register" && (
                      <Text
                        type="supporting"
                        color="secondary"
                        justify="center"
                      >
                        {rich(t("legal.consent"), {
                          terms: (
                            <Link
                              href="/terms"
                              type="supporting"
                              onClick={legal.open("terms")}
                            >
                              {t("legal.terms")}
                            </Link>
                          ),
                          privacy: (
                            <Link
                              href="/privacy"
                              type="supporting"
                              onClick={legal.open("privacy")}
                            >
                              {t("legal.privacy")}
                            </Link>
                          ),
                        })}
                      </Text>
                    )}
                  </VStack>
                </form>
              </VStack>
            </LayoutContent>
          }
        />
      </Dialog>
      {legal.dialog}
    </>
  );
}

// the check that lifts the stricter rate limits (verification/pass-host.tsx) loads through this module: its dialog,
// widget and strings are the ones these forms already load, and a lazy import of its own split a chunk of loaders
// into every page's first load (1.5 KB gzip)
export { default as PassDialog } from "@/components/verification/pass-dialog";
