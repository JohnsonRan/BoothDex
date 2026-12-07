-- Drop the sensitive-value trigger on passkey labels (owner, 2026-12-07).
-- Length (1 to 64 trimmed characters) remains enforced by `user_passkeys_name_check`.

drop trigger if exists user_passkeys_name_no_sensitive_trg on user_passkeys;
drop function if exists reject_sensitive_passkey_name();
