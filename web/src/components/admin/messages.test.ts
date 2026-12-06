import { expect, test } from "bun:test";
import { ApiError } from "@/lib/api";
import { type AdminKey, adminTranslator, errorText } from "./messages";

// A refusal code the console maps beats the generic wording of its status (lib/api.ts errorKey).
const REFUSALS: [number, string, AdminKey][] = [
  [400, "bad_job", "error.badJob"],
  [403, "admin_cannot_be_reset", "error.adminReset"],
  [403, "own_password_in_settings", "error.ownPassword"],
];

test("each mapped refusal reads its own message in every admin language", () => {
  for (const ui of ["zh", "en", "ja"] as const) {
    const t = adminTranslator(ui);
    for (const [status, code, key] of REFUSALS) {
      const text = errorText(t, new ApiError(status, "x", code));
      expect(text, `${ui} ${code}`).toBe(t(key));
      expect(text, `${ui} ${code}`).not.toBe(t("error.failed"));
      expect(text, `${ui} ${code}`).not.toBe(t("gate.forbiddenTitle"));
    }
  }
});
