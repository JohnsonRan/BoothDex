//! Ceremonies between their options and their finish: bounded, expiring, bound to who started them, and used once.
//!
//! `take` checks expiry and the binding before it removes an entry, under the same lock, so a request from another
//! browser, account, session or purpose cannot spend someone else's ceremony; the lock is released before any
//! cryptography or database work.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

use super::CEREMONY_TTL;
use crate::limit::RateLimited;

/// What an authenticated ceremony is for; a step-up challenge does not finish a registration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    Register,
    Reauth,
}

/// Who may finish a ceremony.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Binding {
    /// the SHA-256 of the browser's `pk_ctx` cookie
    Browser([u8; 32]),
    /// the account, and the SHA-256 of its session token
    Session {
        purpose: Purpose,
        user_id: i64,
        session: Vec<u8>,
    },
}

impl Binding {
    fn user(&self) -> Option<i64> {
        match self {
            Self::Session { user_id, .. } => Some(*user_id),
            Self::Browser(_) => None,
        }
    }
}

/// How a registration's options were allowed; its finish checks the same again under the account's lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Enrolment {
    /// the current password, accepted only while the account has no passkey
    Password,
    /// a step-up of the session within the last 10 minutes
    Fresh,
}

pub(crate) enum State {
    Login(passkey_auth::AuthenticationState),
    Reauth(passkey_auth::AuthenticationState),
    Register(passkey_auth::RegistrationState, Enrolment),
}

struct Entry {
    binding: Binding,
    expires: Instant,
    state: State,
}

pub(crate) struct Store {
    entries: Mutex<HashMap<[u8; 16], Entry>>,
    cap: usize,
    /// the most ceremonies one account keeps; a new one ends its oldest
    per_user: Option<usize>,
}

/// Why `take` found no ceremony; each answers the same to the client.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Gone;

impl Store {
    pub(crate) fn new(cap: usize, per_user: Option<usize>) -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            cap,
            per_user,
        }
    }

    /// Keeps `state` for its finish and returns the ceremony's id; a 429 while the store is full of live ceremonies.
    pub(crate) fn put(&self, binding: Binding, state: State) -> Result<String, RateLimited> {
        let mut id = [0u8; 16];
        getrandom::fill(&mut id).map_err(|_| RateLimited::after(1))?;
        let now = Instant::now();
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|_, e| e.expires > now);
        if let (Some(max), Some(user)) = (self.per_user, binding.user()) {
            let mut own: Vec<([u8; 16], Instant)> = entries
                .iter()
                .filter(|(_, e)| e.binding.user() == Some(user))
                .map(|(k, e)| (*k, e.expires))
                .collect();
            own.sort_by_key(|(_, expires)| *expires);
            for (key, _) in own.iter().take((own.len() + 1).saturating_sub(max)) {
                entries.remove(key);
            }
        }
        if entries.len() >= self.cap {
            let soonest = entries.values().map(|e| e.expires).min().unwrap_or(now);
            return Err(RateLimited::after(
                soonest.saturating_duration_since(now).as_secs().max(1),
            ));
        }
        entries.insert(
            id,
            Entry {
                binding,
                expires: now + CEREMONY_TTL,
                state,
            },
        );
        Ok(super::stored::to_b64url(&id))
    }

    /// The ceremony `id`, removed, when it is live and `binding` started it. A ceremony of another binding stays.
    pub(crate) fn take(&self, id: &str, binding: &Binding) -> Result<State, Gone> {
        let key: [u8; 16] = super::stored::b64url(id)
            .and_then(|b| b.try_into().ok())
            .ok_or(Gone)?;
        let mut entries = self.entries.lock().unwrap();
        let entry = entries.get(&key).ok_or(Gone)?;
        if entry.expires <= Instant::now() {
            entries.remove(&key);
            return Err(Gone);
        }
        if entry.binding != *binding {
            return Err(Gone);
        }
        Ok(entries.remove(&key).ok_or(Gone)?.state)
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.lock().unwrap().len()
    }

    /// Makes every ceremony expire now.
    #[cfg(test)]
    pub(crate) fn expire_all(&self) {
        self.entries
            .lock()
            .unwrap()
            .values_mut()
            .for_each(|e| e.expires = Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login() -> State {
        State::Login(
            passkey_auth::Webauthn::new("boothdex.test", "B", "https://boothdex.test")
                .start_authentication(&[])
                .1,
        )
    }

    fn session(user_id: i64, session: u8) -> Binding {
        Binding::Session {
            purpose: Purpose::Reauth,
            user_id,
            session: vec![session],
        }
    }

    #[test]
    fn a_ceremony_is_taken_once_and_only_by_its_binding() {
        let store = Store::new(4, Some(2));
        let id = store.put(session(1, 1), login()).unwrap();
        // another session of the same account, another purpose, another account: the ceremony stays
        assert_eq!(store.take(&id, &session(1, 2)).err(), Some(Gone));
        let register = Binding::Session {
            purpose: Purpose::Register,
            user_id: 1,
            session: vec![1],
        };
        assert_eq!(store.take(&id, &register).err(), Some(Gone));
        assert_eq!(store.take(&id, &session(2, 1)).err(), Some(Gone));
        assert!(store.take(&id, &session(1, 1)).is_ok());
        assert_eq!(store.take(&id, &session(1, 1)).err(), Some(Gone));
        assert_eq!(store.take("not-an-id", &session(1, 1)).err(), Some(Gone));

        let id = store.put(Binding::Browser([1; 32]), login()).unwrap();
        store.expire_all();
        assert_eq!(
            store.take(&id, &Binding::Browser([1; 32])).err(),
            Some(Gone)
        );
        assert_eq!(store.len(), 0);
    }

    #[test]
    fn the_store_is_bounded_per_account_and_in_all() {
        let store = Store::new(4, Some(2));
        let first = store.put(session(1, 1), login()).unwrap();
        let second = store.put(session(1, 1), login()).unwrap();
        // a third of the same account ends its oldest
        let third = store.put(session(1, 1), login()).unwrap();
        assert_eq!(store.take(&first, &session(1, 1)).err(), Some(Gone));
        assert!(
            store.take(&second, &session(1, 1)).is_ok()
                && store.take(&third, &session(1, 1)).is_ok()
        );
        for user in 2..6 {
            store.put(session(user, 1), login()).unwrap();
        }
        let full = store.put(session(9, 1), login()).unwrap_err();
        assert!(full.retry_after >= 1);
        store.expire_all();
        assert!(store.put(session(9, 1), login()).is_ok());
    }
}
