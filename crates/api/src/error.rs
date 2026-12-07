//! What a handler answers when it does not succeed: a refusal the caller can act on, a rate limit, or a failure
//! inside the API. Handlers return `Result<Response, ApiError>` and leave with `?`.

use std::borrow::Cow;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::limit::RateLimited;
use crate::v1::problem::Problem;

/// Every refusal the API answers with. Its name in snake_case is the `code` of the error body, which the site
/// words in the visitor's language (web/src/lib/messages.ts, web/src/components/admin/messages.ts): the generated
/// `Refusal` type of web/src/lib/api-types.ts fails the site's type check when a code it names is not listed here.
/// The message is for other clients and for a browser still running a script that matched on it.
#[derive(Clone, Copy, Debug, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub(crate) enum Refusal {
    SignInRequired,
    AdminsOnly,
    CrossSiteRequest,
    BadCredentials,
    TooManyAttempts,
    AccountDisabled,
    RegistrationClosed,
    DisplayNameRequired,
    BadUsername,
    BadEmail,
    PasswordTooShort,
    NameTaken,
    PasswordUnchanged,
    WrongCurrentPassword,
    WrongPassword,
    AdminCannotDelete,
    /// answered with the reason `account::profile::validate_preferences` gives
    BadPreferences,
    UnknownItem,
    /// an avatar the catalogue does not list
    UnknownAvatar,
    /// a request the API reads but refuses as a whole; the message says why
    BadRequest,
    BadSavedSearch,
    SavedSearchLimit,
    UnknownSavedSearch,
    NoSuchUser,
    AdminCannotBeDisabled,
    /// another admin's password, reset by an admin who is not first in `ADMIN_USERNAMES`
    AdminCannotBeReset,
    /// an admin's reset of their own password, which signs them out of the console showing it
    OwnPasswordInSettings,
    NoSuchJob,
    BadJob,
    JobAlreadyActive,
    JobNotActive,
    NoSuchSchedule,
    BadSchedule,
    BadAiSettings,
    /// a stored key goes only to the base URL it was entered for
    AiKeyRequired,
    /// AI_API_KEY is set and AI_BASE_URL is not: only the server environment may move that key
    AiBaseUrlLocked,
    AiNotConfigured,
    /// answered with what the provider said, for the admin who runs that connection
    ProviderFailed,
    /// a form behind Turnstile while either Turnstile key is unset
    VerificationUnavailable,
    VerificationFailed,
    /// a 429 from the stricter limit of a visitor without a pass, with the site key of the check that lifts it
    /// (limit.rs `RateLimited`, which answers it with `Retry-After`)
    VerificationOffered,
    /// a save that would put Turnstile in front of sign-in with keys no check has proved; the body names the site key
    /// to prove (admin/turnstile.rs `proof_required`)
    VerificationRequired,
    BadTurnstileSettings,
    BadGuestbookEntry,
    NoSuchEntry,
    /// `SITE_URL` is an IP address, or plain HTTP other than localhost (account/passkey)
    PasskeysUnavailable,
    /// a new passkey of an algorithm outside ML-DSA, ES384 and RS256, a 256-bit elliptic curve included
    UnsupportedPasskeyAlgorithm,
    /// the account has a passkey, so only a passkey step-up is accepted
    PasskeyReauthRequired,
    /// a write that needs a session stepped up within the last 10 minutes (account/passkey/step_up.rs)
    ReauthRequired,
    PasskeyLimitReached,
    PasskeyExists,
    UnknownPasskey,
    BadPasskeyName,
    NoPasskeys,
}

impl Refusal {
    pub(crate) fn parts(self) -> (StatusCode, &'static str) {
        use StatusCode as S;
        match self {
            Self::SignInRequired => (S::UNAUTHORIZED, "Sign in required"),
            Self::AdminsOnly => (S::FORBIDDEN, "Admins only"),
            Self::CrossSiteRequest => (
                S::FORBIDDEN,
                "Requests from another site can't change anything.",
            ),
            Self::BadCredentials => (S::UNAUTHORIZED, "Incorrect username or password."),
            Self::TooManyAttempts => (S::TOO_MANY_REQUESTS, "Too many attempts. Try again later."),
            Self::AccountDisabled => (S::FORBIDDEN, "This account is disabled."),
            Self::RegistrationClosed => (S::FORBIDDEN, "Registration is closed."),
            Self::DisplayNameRequired => (S::BAD_REQUEST, "Display name is required."),
            Self::BadUsername => (
                S::BAD_REQUEST,
                "Username must be 3-24 letters, digits or underscores.",
            ),
            Self::BadEmail => (S::BAD_REQUEST, "Invalid email."),
            Self::PasswordTooShort => (
                S::BAD_REQUEST,
                "Your password must be at least 10 characters.",
            ),
            Self::NameTaken => (S::CONFLICT, "Username or email is already taken."),
            Self::PasswordUnchanged => (
                S::BAD_REQUEST,
                "Your new password must be different from your current password.",
            ),
            Self::WrongCurrentPassword => (S::FORBIDDEN, "Current password is incorrect."),
            Self::WrongPassword => (S::FORBIDDEN, "Password is incorrect."),
            Self::AdminCannotDelete => (S::CONFLICT, "Admins can't delete their account."),
            Self::BadPreferences => (S::BAD_REQUEST, "Invalid preferences."),
            Self::UnknownItem => (S::NOT_FOUND, "Unknown item."),
            Self::UnknownAvatar => (S::BAD_REQUEST, "Unknown avatar."),
            Self::BadRequest => (S::BAD_REQUEST, "Invalid request."),
            Self::BadSavedSearch => (S::BAD_REQUEST, "Invalid name or query."),
            Self::SavedSearchLimit => (S::CONFLICT, "Saved search limit reached."),
            Self::UnknownSavedSearch => (S::NOT_FOUND, "Unknown saved search."),
            Self::NoSuchUser => (S::NOT_FOUND, "No such user"),
            Self::AdminCannotBeDisabled => (S::CONFLICT, "Admins can't be disabled."),
            Self::AdminCannotBeReset => (
                S::FORBIDDEN,
                "Only the first admin in ADMIN_USERNAMES can reset another admin's password.",
            ),
            Self::OwnPasswordInSettings => (S::FORBIDDEN, "Change your own password in Settings."),
            Self::NoSuchJob => (S::NOT_FOUND, "No such job"),
            Self::BadJob => (S::BAD_REQUEST, "Unknown kind or invalid params"),
            Self::JobAlreadyActive => (
                S::CONFLICT,
                "A job of this kind is already queued or running",
            ),
            Self::JobNotActive => (S::CONFLICT, "Job is not queued or running"),
            Self::NoSuchSchedule => (S::NOT_FOUND, "No such schedule"),
            Self::BadSchedule => (
                S::BAD_REQUEST,
                "Interval must be 5–10080 minutes; params must be an object",
            ),
            Self::BadAiSettings => (
                S::BAD_REQUEST,
                "Base URL must be http(s):// on a public address, without ?, # or credentials; model ≤ 100 chars; key ≤ 500 chars; reasoning effort: none, minimal, low, medium, high or xhigh",
            ),
            Self::AiKeyRequired => (
                S::BAD_REQUEST,
                "Enter the API key again to change the base URL",
            ),
            Self::AiBaseUrlLocked => (
                S::CONFLICT,
                "The server environment sets AI_API_KEY; set AI_BASE_URL there to change the base URL",
            ),
            Self::AiNotConfigured => (S::BAD_REQUEST, "Set the base URL and API key first"),
            Self::ProviderFailed => (S::BAD_GATEWAY, "The AI provider failed."),
            Self::VerificationUnavailable => (S::SERVICE_UNAVAILABLE, "This form isn't open yet."),
            Self::VerificationFailed => (S::FORBIDDEN, "Verification failed. Try again."),
            Self::VerificationOffered => (S::TOO_MANY_REQUESTS, crate::limit::TOO_MANY),
            Self::VerificationRequired => {
                (S::FORBIDDEN, "Pass the verification with these keys first.")
            }
            Self::BadTurnstileSettings => (
                S::BAD_REQUEST,
                "Keys must be 1-200 printable ASCII characters.",
            ),
            Self::BadGuestbookEntry => (
                S::BAD_REQUEST,
                "Nickname must be 1-24 characters and message 1-500 characters in at most 10 lines.",
            ),
            Self::NoSuchEntry => (S::NOT_FOUND, "No such message"),
            Self::PasskeysUnavailable => (
                S::SERVICE_UNAVAILABLE,
                "Passkeys aren't available at this site address.",
            ),
            Self::UnsupportedPasskeyAlgorithm => (
                S::BAD_REQUEST,
                "This passkey uses an algorithm BoothDex doesn't accept. Use a passkey with ML-DSA, ES384 or RS256.",
            ),
            Self::PasskeyReauthRequired => {
                (S::FORBIDDEN, "Confirm with one of your passkeys first.")
            }
            Self::ReauthRequired => (S::FORBIDDEN, "Confirm it's you first."),
            Self::PasskeyLimitReached => (S::CONFLICT, "Passkey limit reached."),
            Self::PasskeyExists => (S::CONFLICT, "This passkey is already registered."),
            Self::UnknownPasskey => (S::NOT_FOUND, "Unknown passkey."),
            Self::BadPasskeyName => (
                S::BAD_REQUEST,
                "Name must be 1-64 characters and must not look like a password, key or card number.",
            ),
            Self::NoPasskeys => (S::BAD_REQUEST, "This account has no passkeys."),
        }
    }

    /// This refusal with a message of its own in place of the listed one.
    pub(crate) fn with(self, message: impl Into<Cow<'static, str>>) -> ApiError {
        ApiError::Refused(self, message.into())
    }
}

/// PostgreSQL `text` and `jsonb` cannot hold U+0000: a bound NUL fails the statement, and the caller would get a 500
/// instead of the refusal its input deserves. Request text checks this before it is bound.
pub(crate) fn storable(s: &str) -> bool {
    !s.contains('\0')
}

pub(crate) enum ApiError {
    Refused(Refusal, Cow<'static, str>),
    Limited(RateLimited),
    /// A refusal that lifts after the given whole seconds, answered with `Retry-After`: a lockout.
    Locked(Refusal, u64),
    /// Logged here; the caller is told nothing of the cause.
    Internal(anyhow::Error),
}

/// The JSON body of the admin routes (`/api/admin`), with the `Problem` that version 1 answers instead (v1/problem.rs).
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (mut response, problem) = match self {
            Self::Refused(refusal, message) => {
                let body = Json(json!({ "ok": false, "code": refusal, "error": message }));
                (
                    (refusal.parts().0, body).into_response(),
                    Problem::refused(refusal, message),
                )
            }
            Self::Limited(limited) => return limited.into_response(),
            Self::Locked(refusal, retry_after) => {
                let mut response = Self::from(refusal).into_response();
                response
                    .headers_mut()
                    .insert(axum::http::header::RETRY_AFTER, retry_after.into());
                return response;
            }
            Self::Internal(cause) => {
                eprintln!("error: {cause:#}");
                (
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({ "ok": false, "error": "internal error" })),
                    )
                        .into_response(),
                    Problem::internal(),
                )
            }
        };
        response.extensions_mut().insert(problem);
        response
    }
}

impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> Self {
        Self::Internal(e.into())
    }
}

impl From<Refusal> for ApiError {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal, refusal.parts().1.into())
    }
}

impl From<RateLimited> for ApiError {
    fn from(limited: RateLimited) -> Self {
        Self::Limited(limited)
    }
}
