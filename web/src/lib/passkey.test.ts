import { afterEach, describe, expect, test } from "bun:test";
import {
  isValidBase64Url,
  syncAcceptedCredentials,
  webauthnErrorName,
} from "./passkey";

const origWindow = globalThis.window;
const origWarn = console.warn;

afterEach(() => {
  globalThis.window = origWindow;
  console.warn = origWarn;
});

describe("isValidBase64Url", () => {
  test("accepts valid unpadded base64url strings", () => {
    expect(isValidBase64Url("AQIDBA")).toBe(true);
    expect(isValidBase64Url("dGVzdC1jcmVkLTE")).toBe(true);
    expect(isValidBase64Url("abc-_123")).toBe(true);
  });

  test("rejects padded, empty, invalid-length, and non-base64url strings", () => {
    expect(isValidBase64Url("")).toBe(false);
    expect(isValidBase64Url("A")).toBe(false); // length % 4 === 1
    expect(isValidBase64Url("AQID=")).toBe(false); // padded
    expect(isValidBase64Url("cred:01")).toBe(false);
    expect(isValidBase64Url("abc+def/")).toBe(false);
    expect(isValidBase64Url(null)).toBe(false);
    expect(isValidBase64Url(123)).toBe(false);
  });
});

function fakePkc(
  signalAllAcceptedCredentials: (opts: unknown) => Promise<void>,
) {
  return Object.assign(() => {}, { signalAllAcceptedCredentials });
}

describe("syncAcceptedCredentials", () => {
  test("passes server rpId and valid Base64URL ids to signalAllAcceptedCredentials", async () => {
    let called: unknown = null;
    globalThis.window = {
      PublicKeyCredential: fakePkc(async (opts) => {
        called = opts;
      }),
    } as unknown as Window & typeof globalThis;

    await syncAcceptedCredentials("boothdex.test", "AQIDBA", [
      "dGVzdC1jcmVkLTE",
    ]);
    expect(called).toEqual({
      rpId: "boothdex.test",
      userId: "AQIDBA",
      allAcceptedCredentialIds: ["dGVzdC1jcmVkLTE"],
    });
  });

  test("skips invalid Base64URL ids with console.warn and never throws", async () => {
    let called = false;
    let warned = false;
    globalThis.window = {
      PublicKeyCredential: fakePkc(async () => {
        called = true;
      }),
    } as unknown as Window & typeof globalThis;
    console.warn = () => {
      warned = true;
    };

    await syncAcceptedCredentials("boothdex.test", "AQIDBA", ["bad=pad"]);
    expect(called).toBe(false);
    expect(warned).toBe(true);
  });

  test("swallows Signal API errors with console.warn", async () => {
    let warned = false;
    globalThis.window = {
      PublicKeyCredential: fakePkc(async () => {
        throw new Error("boom");
      }),
    } as unknown as Window & typeof globalThis;
    console.warn = () => {
      warned = true;
    };

    await syncAcceptedCredentials("boothdex.test", "AQIDBA", []);
    expect(warned).toBe(true);
  });
});

describe("webauthnErrorName", () => {
  test("extracts DOMException and Error names", () => {
    expect(webauthnErrorName(new DOMException("x", "NotSupportedError"))).toBe(
      "NotSupportedError",
    );
    expect(webauthnErrorName(new Error("x"))).toBe("Error");
    expect(webauthnErrorName("nope")).toBeUndefined();
  });
});
