//! Adding a passkey: `POST /me/passkeys/options`, then `POST /me/passkeys`.
//!
//! An account without a passkey proves itself with its current password or a fresh session; an account with one
//! needs a fresh passkey step-up, so a stolen password never adds a key. The finish checks the same again under the
//! account's lock and the session's: a concurrent first passkey makes a password-approved second one fail, and a
//! session signed out meanwhile adds nothing. The first passkey ends every password step-up of the account.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use passkey_auth::CredentialId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::attest::{self, RegistrationJson};
use super::cose::ALLOWED_COSE_ALGS;
use super::step_up::{clear_password_freshness, lock_session};
use super::store::{Binding, Enrolment, Purpose, State as Ceremony};
use super::stored::{StoredPasskey, to_b64url};
use super::{CEREMONY_TTL, MAX_PASSKEYS, NO_STORE, name, permit, relying_party};
use crate::account::password::check_own_password;
use crate::account::{cookie_token, require_user, token_hash};
use crate::error::Refusal;
use crate::limit::ClientIp;
use crate::{ApiError, AppState};

/// A passkey as Settings lists it; `id` is the credential id in Base64URL.
#[derive(Debug, Serialize, sqlx::FromRow)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct PasskeyItem {
    pub(crate) id: String,
    pub(crate) name: String,
    /// synced or backed up by its provider
    pub(crate) backed_up: bool,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) last_used_at: Option<DateTime<Utc>>,
}

/// The columns of a `PasskeyItem`, its id as `stored::to_b64url` writes it: PostgreSQL's base64 breaks lines every 76
/// characters and pads, and `translate` drops both.
pub(crate) const ITEM: &str = "translate(encode(credential_id, 'base64'), E'+/=\\n', '-_') as id, name, backed_up, created_at, last_used_at";

fn session(headers: &HeaderMap) -> Result<Vec<u8>, ApiError> {
    Ok(token_hash(
        &cookie_token(headers).ok_or(Refusal::SignInRequired)?,
    ))
}

#[derive(Default, Deserialize)]
pub(crate) struct EnrolOptions {
    /// the current password, which only an account without a passkey and without a fresh session sends
    #[serde(default)]
    pub(crate) password: Option<String>,
}

pub(crate) async fn options(
    State(s): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Json(b): Json<EnrolOptions>,
) -> Result<Response, ApiError> {
    let u = require_user(&s, &headers).await?;
    let rp = relying_party(&s)?;
    let session = session(&headers)?;
    let live = lock_session(&mut *s.pool.acquire().await?, &session, u.id)
        .await?
        .ok_or(Refusal::SignInRequired)?;
    let existing: Vec<(Vec<u8>, Value)> = sqlx::query_as("select credential_id, passkey from user_passkeys where user_id = $1 order by created_at, id")
        .bind(u.id)
        .fetch_all(&s.pool)
        .await?;
    let enrolment = match (existing.is_empty(), b.password) {
        (true, _) if live.fresh => Enrolment::Fresh,
        (true, Some(password)) => {
            check_own_password(&s, ip, u.id, password, Refusal::WrongPassword).await?;
            Enrolment::Password
        }
        (false, _) if live.fresh_by_passkey() => Enrolment::Fresh,
        (false, Some(_)) => return Err(Refusal::PasskeyReauthRequired.into()),
        (_, None) => return Err(Refusal::ReauthRequired.into()),
    };
    if existing.len() as i64 >= MAX_PASSKEYS {
        return Err(Refusal::PasskeyLimitReached.into());
    }
    let (handle, username, display_name): (Vec<u8>, String, String) = sqlx::query_as(
        "select uuid_send(webauthn_id), username, display_name from users where id = $1",
    )
    .bind(u.id)
    .fetch_one(&s.pool)
    .await?;
    let ids: Vec<CredentialId> = existing
        .iter()
        .map(|(id, _)| CredentialId(id.clone()))
        .collect();
    let (challenge, state) =
        rp.webauthn
            .start_registration(&handle, &username, &display_name, &ids);
    let exclude: Vec<Value> = existing
        .into_iter()
        .map(|(id, passkey)| {
            let transports = StoredPasskey::read(passkey)
                .map(|p| p.transports)
                .unwrap_or_default();
            json!({ "type": "public-key", "id": to_b64url(&id), "transports": transports })
        })
        .collect();
    // BoothDex's own list, not passkey-auth's: it would offer ES256 and EdDSA, and ask for a resident key only as a
    // preference
    let options = json!({
        "rp": challenge.rp,
        "user": challenge.user,
        "challenge": challenge.challenge,
        "pubKeyCredParams": ALLOWED_COSE_ALGS.iter().map(|alg| json!({ "type": "public-key", "alg": alg })).collect::<Vec<_>>(),
        "timeout": CEREMONY_TTL.as_millis(),
        "excludeCredentials": exclude,
        "authenticatorSelection": { "residentKey": "required", "requireResidentKey": true, "userVerification": "required" },
        "attestation": "none",
    });
    let binding = Binding::Session {
        purpose: Purpose::Register,
        user_id: u.id,
        session,
    };
    let id = s
        .ceremonies
        .user
        .put(binding, Ceremony::Register(state, enrolment))?;
    Ok((
        [NO_STORE],
        Json(super::Ceremony {
            challenge_id: id,
            options,
        }),
    )
        .into_response())
}

#[derive(Deserialize)]
pub(crate) struct Enrol {
    pub(crate) challenge_id: String,
    pub(crate) name: String,
    pub(crate) credential: RegistrationJson,
}

fn unverified() -> ApiError {
    Refusal::BadRequest.with("The passkey could not be verified.")
}

/// The refusal a refused insert deserves: a credential already registered, or a label the database refuses.
fn insert_refusal(e: sqlx::Error) -> ApiError {
    let Some(db) = e.as_database_error() else {
        return e.into();
    };
    match (db.code().as_deref(), db.constraint()) {
        (Some("23505"), Some("user_passkeys_credential_id_key")) => Refusal::PasskeyExists.into(),
        (Some("23514"), Some(c)) if c.starts_with("user_passkeys_name") => {
            Refusal::BadPasskeyName.into()
        }
        _ => e.into(),
    }
}

pub(crate) async fn finish(
    State(s): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(b): Json<Enrol>,
) -> Result<Response, ApiError> {
    let u = require_user(&s, &headers).await?;
    let rp = relying_party(&s)?;
    let session = session(&headers)?;
    let label = name::valid(&b.name).ok_or(Refusal::BadPasskeyName)?;
    let _permit = permit(&s.ceremonies.auth_verify).await?;
    let binding = Binding::Session {
        purpose: Purpose::Register,
        user_id: u.id,
        session: session.clone(),
    };
    let Ok(Ceremony::Register(state, enrolment)) =
        s.ceremonies.user.take(&b.challenge_id, &binding)
    else {
        return Err(Refusal::BadRequest.with("The passkey request expired. Try again."));
    };
    let checked = attest::check(&b.credential).map_err(|e| match e {
        attest::Refused::Unsupported => ApiError::from(Refusal::UnsupportedPasskeyAlgorithm),
        attest::Refused::Malformed => unverified(),
    })?;
    let credential = rp
        .webauthn
        .finish_registration(&state, &checked.response)
        .map_err(|_| unverified())?;
    let (Some(backup_eligible), Some(backup_state)) =
        (credential.backup_eligible, credential.backup_state)
    else {
        return Err(unverified());
    };
    let stored = StoredPasskey {
        public_key_cose: to_b64url(&checked.key.canonical()),
        aaguid: to_b64url(&credential.aaguid),
        counter: credential.counter,
        transports: checked.transports,
        backup_eligible,
        backup_state,
    };

    let mut tx = s.pool.begin().await?;
    let live: Option<i64> =
        sqlx::query_scalar("select id from users where id = $1 and disabled_at is null for update")
            .bind(u.id)
            .fetch_optional(&mut *tx)
            .await?;
    if live.is_none() {
        return Err(Refusal::SignInRequired.into());
    }
    let count: i64 = sqlx::query_scalar("select count(*) from user_passkeys where user_id = $1")
        .bind(u.id)
        .fetch_one(&mut *tx)
        .await?;
    let locked = lock_session(&mut tx, &session, u.id)
        .await?
        .ok_or(Refusal::SignInRequired)?;
    if count >= MAX_PASSKEYS {
        return Err(Refusal::PasskeyLimitReached.into());
    }
    if count > 0 && !locked.fresh_by_passkey() {
        return Err(Refusal::PasskeyReauthRequired.into());
    }
    if count == 0 && enrolment == Enrolment::Fresh && !locked.fresh {
        return Err(Refusal::ReauthRequired.into());
    }
    let item: PasskeyItem = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "insert into user_passkeys (user_id, credential_id, algorithm, passkey, name, backed_up) values ($1, $2, $3, $4, $5, $6) returning {ITEM}"
    )))
    .bind(u.id)
    .bind(&checked.credential_id)
    .bind(checked.key.alg() as i32)
    .bind(stored.json())
    .bind(&label)
    .bind(backup_state)
    .fetch_one(&mut *tx)
    .await
    .map_err(insert_refusal)?;
    if count == 0 {
        clear_password_freshness(&mut tx, u.id).await?;
    }
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(item)).into_response())
}
