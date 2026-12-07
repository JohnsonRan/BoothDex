//! The passkey routes through the router `main` serves, on a site that offers passkeys (`ORIGIN`) or one that does
//! not. Every answer under `/api/v1`, and every body the API accepts, is checked against docs/openapi.yaml, so these
//! tests are the spec tests of the passkey routes with passkeys on.

use std::sync::Arc;

use reqwest::Method;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::RelyingParty;
use super::soft::Authenticator;
use crate::AppState;
use crate::limit::{Limits, RateLimiter};
use crate::v1::spec_tests::{check, check_request};

pub(crate) const ORIGIN: &str = "http://localhost:3000";
pub(crate) const PASSWORD: &str = "correct horse battery";

pub(crate) struct Site {
    pub(crate) state: Arc<AppState>,
    base: String,
    http: reqwest::Client,
}

/// An answer: its status, its JSON body (`null` without one) and its headers.
#[derive(Debug)]
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) body: Value,
    pub(crate) headers: reqwest::header::HeaderMap,
}

impl Answer {
    pub(crate) fn code(&self) -> (u16, &str) {
        (self.status, self.body["code"].as_str().unwrap_or_default())
    }

    /// The value of the cookie `name` the answer sets, and the rest of its Set-Cookie line.
    pub(crate) fn cookie(&self, name: &str) -> Option<(String, String)> {
        self.headers
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(|line| {
                let (pair, attributes) = line.split_once(';').unwrap_or((line, ""));
                let value = pair.strip_prefix(&format!("{name}="))?;
                Some((value.to_owned(), attributes.trim().to_owned()))
            })
    }

    /// The new session token the answer sets.
    pub(crate) fn session(&self) -> String {
        self.cookie("session")
            .unwrap_or_else(|| panic!("no session cookie: {self:?}"))
            .0
    }
}

impl Site {
    /// A site that offers passkeys at `ORIGIN`.
    pub(crate) async fn new(pool: PgPool) -> Self {
        Self::serve(pool, true).await
    }

    /// A site on an IP address, which offers none.
    pub(crate) async fn without_passkeys(pool: PgPool) -> Self {
        Self::serve(pool, false).await
    }

    async fn serve(pool: PgPool, passkeys: bool) -> Self {
        let state = Arc::into_inner(crate::account::test_state(pool)).unwrap();
        // room for every request of a test; the routes' buckets are tested in v1/tests.rs
        let roomy = || RateLimiter::new(1000.0, 1000.0, 64);
        let limits = Limits {
            auth: roomy(),
            account: roomy(),
            passkey_options: roomy(),
            ..Limits::default()
        };
        let webauthn = if passkeys {
            RelyingParty::from_site_url(ORIGIN)
        } else {
            None
        };
        let state = Arc::new(AppState {
            webauthn,
            limits,
            ..state
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = crate::app(state.clone());
        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
        });
        Self {
            state,
            base,
            http: reqwest::Client::new(),
        }
    }

    /// Sends `method` `path` (under `/api/v1` unless it starts with `/api/`) with the cookies `cookies` and a JSON
    /// `body`, from the address `198.51.100.1`.
    pub(crate) async fn send(
        &self,
        method: Method,
        path: &str,
        cookies: &str,
        body: Option<&Value>,
    ) -> Answer {
        let (url, v1) = if path.starts_with("/api/") {
            (format!("{}{path}", self.base), false)
        } else {
            (format!("{}/api/v1{path}", self.base), true)
        };
        let mut request = self
            .http
            .request(method.clone(), url)
            .header("x-forwarded-for", "198.51.100.1");
        if !cookies.is_empty() {
            request = request.header("cookie", cookies);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let r = request.send().await.unwrap();
        let status = r.status();
        let headers = r.headers().clone();
        let media = headers
            .get("content-type")
            .map(|m| m.to_str().unwrap().to_owned());
        let text = r.text().await.unwrap();
        if v1 {
            if let Some(body) = body {
                check_request(&method, path, status, "application/json", &body.to_string());
            }
            check(&method, path, status, media.as_deref(), &text);
        }
        Answer {
            status: status.as_u16(),
            body: serde_json::from_str(&text).unwrap_or(Value::Null),
            headers,
        }
    }

    pub(crate) async fn post(&self, path: &str, session: &str, body: Option<Value>) -> Answer {
        self.send(
            Method::POST,
            path,
            &format!("session={session}"),
            body.as_ref(),
        )
        .await
    }

    /// Adds `a` as a passkey of the session's account, the options confirmed by `password` when given.
    pub(crate) async fn enrol(
        &self,
        session: &str,
        a: &mut Authenticator,
        password: Option<&str>,
    ) -> Answer {
        let options = self
            .post(
                "/me/passkeys/options",
                session,
                Some(password.map_or(json!({}), |p| json!({ "password": p }))),
            )
            .await;
        if options.status != 200 {
            return options;
        }
        let credential = a.register(&options.body["options"]);
        self.finish_enrol(session, &options.body["challenge_id"], credential)
            .await
    }

    pub(crate) async fn finish_enrol(
        &self,
        session: &str,
        challenge_id: &Value,
        credential: Value,
    ) -> Answer {
        self.post(
            "/me/passkeys",
            session,
            Some(
                json!({ "challenge_id": challenge_id, "name": "Laptop", "credential": credential }),
            ),
        )
        .await
    }

    /// A sign-in challenge and the `pk_ctx` cookie it came with.
    pub(crate) async fn login_options(&self) -> (Value, String) {
        let options = self
            .send(Method::POST, "/auth/passkey/options", "", None)
            .await;
        assert_eq!(options.status, 200, "{options:?}");
        let context = options.cookie("pk_ctx").unwrap().0;
        (options.body, format!("pk_ctx={context}"))
    }

    pub(crate) async fn finish_login(
        &self,
        context: &str,
        challenge_id: &Value,
        credential: Value,
    ) -> Answer {
        let body = json!({ "challenge_id": challenge_id, "credential": credential });
        self.send(Method::POST, "/auth/passkey/login", context, Some(&body))
            .await
    }

    /// Signs in with `a`.
    pub(crate) async fn login(&self, a: &mut Authenticator) -> Answer {
        let (ceremony, context) = self.login_options().await;
        let credential = a.assert(&ceremony["options"]);
        self.finish_login(&context, &ceremony["challenge_id"], credential)
            .await
    }

    /// Steps the session up with `a`; the answer sets the rotated session's cookie.
    pub(crate) async fn reauth(&self, session: &str, a: &mut Authenticator) -> Answer {
        let options = self.post("/me/reauth/options", session, None).await;
        if options.status != 200 {
            return options;
        }
        let credential = a.assert(&options.body["options"]);
        self.post(
            "/me/reauth",
            session,
            Some(json!({ "challenge_id": options.body["challenge_id"], "credential": credential })),
        )
        .await
    }
}

/// An account whose password is `PASSWORD`, signed in with the session token `tok-<name>` for a day; `fresh` gives
/// that session a password step-up a moment ago.
pub(crate) async fn account(pool: &PgPool, name: &str, admin: bool, fresh: bool) -> (i64, String) {
    let hash = crate::account::hash_password(PASSWORD.into())
        .await
        .ok()
        .unwrap();
    let id: i64 = sqlx::query_scalar("insert into users (username, email, display_name, password_hash, is_admin) values ($1, $1 || '@example.test', $1, $2, $3) returning id")
        .bind(name)
        .bind(hash)
        .bind(admin)
        .fetch_one(pool)
        .await
        .unwrap();
    let token = format!("tok-{name}");
    let stepped = if fresh { "now()" } else { "null" };
    let method = if fresh { "'password'" } else { "null" };
    let sql = format!(
        "insert into sessions (token_hash, user_id, expires_at, reauth_at, reauth_method) values ($1, $2, now() + interval '1 day', {stepped}, {method})"
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(crate::account::token_hash(&token))
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
    (id, token)
}

/// The stored counter of the passkey `a`.
pub(crate) async fn counter(pool: &PgPool, a: &Authenticator) -> Option<i64> {
    sqlx::query_scalar(
        "select (passkey->>'counter')::bigint from user_passkeys where credential_id = $1",
    )
    .bind(&a.credential_id)
    .fetch_optional(pool)
    .await
    .unwrap()
}
