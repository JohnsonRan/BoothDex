// Native WebAuthn (Passkey) client helpers.
// Uses native PublicKeyCredential JSON & capability APIs directly; dynamically loads `webauthn-polyfills`
// only when the browser exposes PublicKeyCredential but lacks the newer JSON/capability helpers, keeping
// the home page's first load untouched.

const BASE64URL = /^[A-Za-z0-9_-]+$/;

type PkcStatic = typeof PublicKeyCredential & {
  getClientCapabilities?: () => Promise<Record<string, boolean>>;
  parseCreationOptionsFromJSON?: (
    json: Record<string, unknown>,
  ) => PublicKeyCredentialCreationOptions;
  parseRequestOptionsFromJSON?: (
    json: Record<string, unknown>,
  ) => PublicKeyCredentialRequestOptions;
  signalAllAcceptedCredentials?: (options: {
    rpId: string;
    userId: string;
    allAcceptedCredentialIds: string[];
  }) => Promise<void>;
};

type PkcCredential = PublicKeyCredential & {
  toJSON?: () => Record<string, unknown>;
};

let polyfillPromise: Promise<void> | null = null;

/** True when this browser exposes WebAuthn at all. */
export function hasWebAuthn(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.PublicKeyCredential === "function"
  );
}

/**
 * Ensures `getClientCapabilities`, `parseCreationOptionsFromJSON`, `parseRequestOptionsFromJSON`, and
 * `PublicKeyCredential.prototype.toJSON` exist, dynamically loading `webauthn-polyfills` only if missing.
 */
export async function ensureWebAuthnSupport(): Promise<boolean> {
  if (!hasWebAuthn()) return false;
  const pkc = window.PublicKeyCredential as PkcStatic;
  const needsPolyfill =
    typeof pkc.getClientCapabilities !== "function" ||
    typeof pkc.parseCreationOptionsFromJSON !== "function" ||
    typeof pkc.parseRequestOptionsFromJSON !== "function" ||
    typeof pkc.prototype?.toJSON !== "function";
  if (needsPolyfill) {
    polyfillPromise ??= import("webauthn-polyfills").then(() => undefined);
    await polyfillPromise;
  }
  return true;
}

/** True when the browser supports Conditional UI autofill (`capabilities.conditionalGet === true`). */
export async function supportsConditionalGet(): Promise<boolean> {
  if (!(await ensureWebAuthnSupport())) return false;
  const pkc = window.PublicKeyCredential as PkcStatic;
  try {
    const caps = await pkc.getClientCapabilities?.();
    return caps?.conditionalGet === true;
  } catch {
    return false;
  }
}

/** Strict unpadded Base64URL validator required before invoking WebAuthn Signal APIs. */
export function isValidBase64Url(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length > 0 &&
    value.length % 4 !== 1 &&
    BASE64URL.test(value)
  );
}

/**
 * Synchronizes the signed-in user's accepted passkey IDs with the browser/password manager.
 * Always uses the server-provided `rpId` (never `window.location.hostname`) and logs warnings instead of throwing.
 */
export async function syncAcceptedCredentials(
  rpId: string,
  userId: string,
  credentialIds: string[],
): Promise<void> {
  if (!hasWebAuthn()) return;
  const pkc = window.PublicKeyCredential as PkcStatic;
  if (typeof pkc.signalAllAcceptedCredentials !== "function") return;
  if (
    !rpId ||
    !isValidBase64Url(userId) ||
    !credentialIds.every(isValidBase64Url)
  ) {
    console.warn(
      "SignalAllAcceptedCredentials skipped: server rpId and valid unpadded Base64URL ids are required.",
    );
    return;
  }
  try {
    await pkc.signalAllAcceptedCredentials({
      rpId,
      userId,
      allAcceptedCredentialIds: credentialIds,
    });
  } catch (err) {
    console.warn("SignalAllAcceptedCredentials sync warning:", err);
  }
}

/** Creates a new passkey using native WebAuthn APIs and returns its JSON serialization (`credential.toJSON()`). */
export async function createPasskeyCredential(
  optionsJson: Record<string, unknown>,
  signal?: AbortSignal,
): Promise<Record<string, unknown>> {
  if (!(await ensureWebAuthnSupport())) {
    throw new DOMException("WebAuthn is not available.", "NotSupportedError");
  }
  const pkc = window.PublicKeyCredential as PkcStatic;
  const publicKey = pkc.parseCreationOptionsFromJSON?.(optionsJson);
  if (!publicKey) {
    throw new DOMException(
      "Could not parse creation options.",
      "NotSupportedError",
    );
  }
  const cred = (await navigator.credentials.create({
    publicKey,
    signal,
  })) as PkcCredential | null;
  if (!cred || typeof cred.toJSON !== "function") {
    throw new DOMException("No credential returned.", "NotAllowedError");
  }
  return cred.toJSON() as unknown as Record<string, unknown>;
}

/** Requests a passkey assertion (explicit prompt or Conditional UI) and returns its JSON serialization. */
export async function getPasskeyAssertion(
  optionsJson: Record<string, unknown>,
  opts?: {
    mediation?: CredentialMediationRequirement;
    signal?: AbortSignal;
  },
): Promise<Record<string, unknown>> {
  if (!(await ensureWebAuthnSupport())) {
    throw new DOMException("WebAuthn is not available.", "NotSupportedError");
  }
  const pkc = window.PublicKeyCredential as PkcStatic;
  const publicKey = pkc.parseRequestOptionsFromJSON?.(optionsJson);
  if (!publicKey) {
    throw new DOMException(
      "Could not parse request options.",
      "NotSupportedError",
    );
  }
  const cred = (await navigator.credentials.get({
    publicKey,
    mediation: opts?.mediation,
    signal: opts?.signal,
  })) as PkcCredential | null;
  if (!cred || typeof cred.toJSON !== "function") {
    throw new DOMException("No credential returned.", "NotAllowedError");
  }
  return cred.toJSON() as unknown as Record<string, unknown>;
}

/** The DOMException / Error name for WebAuthn failures (NotAllowedError, AbortError, NotSupportedError, etc.). */
export function webauthnErrorName(err: unknown): string | undefined {
  if (err && typeof err === "object" && "name" in err) {
    const name = (err as { name: unknown }).name;
    return typeof name === "string" ? name : undefined;
  }
  return undefined;
}
