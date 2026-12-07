-- Passkeys (WebAuthn) and the step-up re-authentication that gates admin writes (crates/api/src/account/passkey).
--
-- `users.webauthn_id` is the opaque WebAuthn user handle: random, never the row id, so a handle tells nothing about
-- the account. `user_passkeys.algorithm` admits only ML-DSA-87, ML-DSA-65, ML-DSA-44, ES384 and RS256; every 256-bit
-- elliptic curve (ES256, ESP256, EdDSA, Ed25519) is refused here as well as in the API. `passkey` holds the API's
-- `StoredPasskey` JSON: the canonical public COSE key, AAGUID, counter, transports and both backup flags.
--
-- `sessions.reauth_at` and `reauth_method` record the last step-up of a session; both are null until one happens, so
-- every session that exists before this migration has to step up before an admin write.

alter table users add column if not exists webauthn_id uuid;
update users set webauthn_id = gen_random_uuid() where webauthn_id is null;
alter table users alter column webauthn_id set default gen_random_uuid();
alter table users alter column webauthn_id set not null;
create unique index if not exists users_webauthn_id_key on users (webauthn_id);

create table if not exists user_passkeys (
    id bigserial primary key,
    user_id bigint not null references users (id) on delete cascade,
    credential_id bytea not null unique check (octet_length(credential_id) between 1 and 1023),
    algorithm integer not null check (algorithm in (-50, -49, -48, -35, -257)),
    passkey jsonb not null,
    name text not null check (char_length(trim(name)) between 1 and 64),
    backed_up boolean not null default false,
    created_at timestamptz not null default now(),
    last_used_at timestamptz
);

-- The backstop for crates/AGENTS.md "Sensitive values": a label that looks like a token, a key or a card number is
-- refused with a fixed message. A table check would log the whole row ("Failing row contains ..."); this raises no
-- DETAIL and names no value.
create or replace function reject_sensitive_passkey_name() returns trigger
language plpgsql as $$
begin
    if new.name ~* '(^|[^a-z0-9])(sk-[a-z0-9_-]{12,}|gh[pousr]_[a-z0-9]{16,}|github_pat_[a-z0-9_]{16,}|xox[baprs]-[a-z0-9-]{10,}|akia[0-9a-z]{16}|eyj[a-z0-9_-]{8,}\.eyj|bearer[[:space:]]+[a-z0-9._-]{16,}|-----begin[[:space:]])'
       or regexp_replace(new.name, '[^0-9]', '', 'g') ~ '^[0-9]{13,19}$' then
        raise exception 'sensitive value rejected'
            using errcode = 'check_violation',
                  constraint = 'user_passkeys_name_no_sensitive';
    end if;
    return new;
end;
$$;

drop trigger if exists user_passkeys_name_no_sensitive_trg on user_passkeys;
create trigger user_passkeys_name_no_sensitive_trg
    before insert or update of name on user_passkeys
    for each row execute function reject_sensitive_passkey_name();

create index if not exists user_passkeys_user_id_idx
    on user_passkeys (user_id, created_at desc, id desc);

alter table sessions add column if not exists reauth_at timestamptz;
alter table sessions add column if not exists reauth_method text;

do $$
begin
    if not exists (
        select 1 from pg_constraint where conname = 'sessions_reauth_method_check'
    ) then
        alter table sessions add constraint sessions_reauth_method_check
            check (reauth_method is null or reauth_method in ('password', 'passkey'));
    end if;
    if not exists (
        select 1 from pg_constraint where conname = 'sessions_reauth_pair_check'
    ) then
        alter table sessions add constraint sessions_reauth_pair_check
            check ((reauth_at is null) = (reauth_method is null));
    end if;
end $$;
