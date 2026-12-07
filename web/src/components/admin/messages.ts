// The admin console's strings, kept apart from the public site's catalogue. Admin languages are Chinese,
// Japanese and English; the Chinese keys define AdminKey. Korean, which the admin does not offer,
// reads English.

import { useMemo } from "react";
import { useUi } from "@/components/providers";
import { type ApiErrors, errorKey } from "@/lib/api";
import { format, type UiLang } from "@/lib/messages";
import { adminEn } from "./messages-en";
import { adminJa } from "./messages-ja";
import { adminZh } from "./messages-zh";

export type AdminKey = keyof typeof adminZh;
export type AdminDict = Record<AdminKey, string>;
export type AdminT = (
  key: AdminKey,
  vars?: Record<string, string | number>,
) => string;

const ADMIN: Record<UiLang, AdminDict> = {
  zh: adminZh,
  en: adminEn,
  ja: adminJa,
  ko: adminEn,
};

export function adminTranslator(ui: UiLang): AdminT {
  const dict = ADMIN[ui];
  return (key, vars) => format(dict[key], vars);
}

export function useAdminT(): AdminT {
  const { ui } = useUi();
  return useMemo(() => adminTranslator(ui), [ui]);
}

/** The API errors the console explains (lib/api.ts errorKey); any other failure says only that it failed. */
const ADMIN_ERRORS: ApiErrors<AdminKey> = {
  codes: {
    job_already_active: "error.jobBusy",
    job_not_active: "error.jobIdle",
    ai_not_configured: "error.aiUnset",
    ai_key_required: "error.aiKeyRequired",
    ai_base_url_locked: "error.aiUrlLocked",
    no_such_user: "error.noUser",
    admin_cannot_be_disabled: "error.adminDisable",
    admin_cannot_be_reset: "error.adminReset",
    own_password_in_settings: "error.ownPassword",
    bad_turnstile_settings: "error.turnstileKeys",
    verification_unavailable: "error.turnstileUnset",
    no_such_entry: "error.noEntry",
    bad_job: "error.badJob",
    reauth_required: "error.reauthRequired",
    passkey_reauth_required: "error.passkeyReauth",
    passkeys_unavailable: "error.passkeysUnavailable",
  },
  statuses: {
    401: "gate.signInTitle",
    403: "gate.forbiddenTitle",
    502: "error.provider",
  },
};

/** A failed call's message in the console's language. */
export const errorText = (t: AdminT, e: unknown) =>
  t(errorKey(e, ADMIN_ERRORS, "error.failed"));
