//! Both phases of an assertion check, without a database: every public field `check` reads, and the counter and
//! backup rules `verify_once` applies after the signature.

use serde_json::{Value, json};

use super::super::RelyingParty;
use super::super::cose::{ES384, ML_DSA_44};
use super::super::soft::{AT, Authenticator, BE, BS, Key, UP, UV};
use super::super::stored::{StoredPasskey, to_b64url};
use super::*;

const ORIGIN: &str = "http://localhost:3000";
const CHALLENGE: &[u8] = b"0123456789abcdef0123456789abcdef";
const HANDLE: [u8; 16] = [9; 16];

fn rp() -> RelyingParty {
    RelyingParty::from_site_url(ORIGIN).unwrap()
}

fn authenticator(key: Key) -> Authenticator {
    let mut a = Authenticator::new(key, ORIGIN);
    a.user_handle = HANDLE.to_vec();
    a
}

fn client(kind: &str) -> Value {
    json!({ "type": kind, "challenge": to_b64url(CHALLENGE), "origin": ORIGIN, "crossOrigin": false })
}

/// A signed assertion with `client` as its clientDataJSON and `auth_data` as its authenticator data.
fn signed(a: &Authenticator, client: &Value, auth_data: &[u8]) -> Value {
    a.assertion_json(client.to_string().as_bytes(), auth_data)
}

fn read(json: Value) -> AssertionJson {
    serde_json::from_value(json).unwrap()
}

fn check_discover(json: Value) -> Result<Assertion, Rejected> {
    check(&rp(), CHALLENGE, &read(json), Handle::Discover)
}

/// The row the authenticator's registration stored, with `counter` and `backup_eligible`.
fn row(a: &Authenticator, counter: u32, backup_eligible: bool) -> Row {
    let passkey = StoredPasskey {
        public_key_cose: to_b64url(&a.key.cose()),
        aaguid: to_b64url(&[0; 16]),
        counter,
        transports: vec![],
        backup_eligible,
        backup_state: true,
    };
    Row::new(1, a.key.alg() as i32, passkey.json())
}

#[test]
fn a_well_formed_assertion_passes_the_public_checks() {
    let mut a = authenticator(Key::es384(4));
    a.counter = 7;
    let ok = check_discover(signed(
        &a,
        &client("webauthn.get"),
        &a.auth_data(UP | UV | BE | BS, None),
    ))
    .unwrap();
    assert_eq!(
        (
            ok.credential_id.clone(),
            ok.user_handle.clone(),
            ok.sign_count
        ),
        (a.credential_id.clone(), Some(HANDLE.to_vec()), 7)
    );
    // extensions, flagged, as one CBOR map
    let mut with_extensions = a.auth_data(UP | UV | 0x80, None);
    with_extensions.push(0xa0);
    assert!(check_discover(signed(&a, &client("webauthn.get"), &with_extensions)).is_ok());
}

#[test]
fn every_public_field_is_checked_before_any_lookup() {
    let a = authenticator(Key::es384(4));
    let good = a.auth_data(UP | UV | BE | BS, None);
    let base = signed(&a, &client("webauthn.get"), &good);
    let mut refused: Vec<(&str, Value)> = Vec::new();
    let mut edit = |what: &'static str, change: &dyn Fn(&mut Value)| {
        let mut v = base.clone();
        change(&mut v);
        refused.push((what, v));
    };
    edit("type", &|v| v["type"] = json!("public-key "));
    edit("rawId", &|v| v["rawId"] = json!(to_b64url(b"another")));
    edit("padded id", &|v| {
        v["id"] = json!(format!("{}=", v["id"].as_str().unwrap()))
    });
    edit("empty id", &|v| v["id"] = json!(""));
    edit("long id", &|v| v["id"] = json!(to_b64url(&[1; 1024])));
    edit("handle absent", &|v| {
        v["response"]["userHandle"] = Value::Null
    });
    edit("short handle", &|v| {
        v["response"]["userHandle"] = json!(to_b64url(&[9; 15]))
    });
    edit("padded handle", &|v| {
        v["response"]["userHandle"] = json!(format!("{}==", to_b64url(&HANDLE)))
    });
    edit("empty signature", &|v| {
        v["response"]["signature"] = json!("")
    });
    edit("long signature", &|v| {
        v["response"]["signature"] = json!(to_b64url(&[1; 4628]))
    });
    for (what, v) in refused {
        assert_eq!(check_discover(v).err(), Some(Rejected), "{what}");
    }

    let with_client = |c: Value| signed(&a, &c, &good);
    let mut c = client("webauthn.create");
    assert!(check_discover(with_client(c)).is_err(), "type");
    c = client("webauthn.get");
    c["challenge"] = json!(to_b64url(b"another challenge"));
    assert!(check_discover(with_client(c)).is_err(), "challenge");
    for origin in [
        "http://localhost:3001",
        "https://localhost:3000",
        "http://evil.localhost:3000",
    ] {
        let mut c = client("webauthn.get");
        c["origin"] = json!(origin);
        assert!(check_discover(with_client(c)).is_err(), "{origin}");
    }
    for (key, value) in [
        ("crossOrigin", json!(true)),
        ("crossOrigin", json!("false")),
        ("topOrigin", json!(ORIGIN)),
    ] {
        let mut c = client("webauthn.get");
        c[key] = value;
        assert!(check_discover(with_client(c)).is_err(), "{key}");
    }
    let mut long = client("webauthn.get");
    long["padding"] = json!("x".repeat(4096));
    assert!(
        check_discover(with_client(long)).is_err(),
        "clientDataJSON over 4096 bytes"
    );
    let not_json = a.assertion_json(b"{", &good);
    assert!(check_discover(not_json).is_err());

    let with_auth_data = |d: Vec<u8>| signed(&a, &client("webauthn.get"), &d);
    let other_rp =
        Authenticator::new(Key::es384(4), "http://other.localhost:3000").auth_data(UP | UV, None);
    let mut trailing = good.clone();
    trailing.push(0);
    let mut not_a_map = a.auth_data(UP | UV | 0x80, None);
    not_a_map.push(0x80);
    for (what, data) in [
        ("short", good[..36].to_vec()),
        ("rpIdHash", other_rp),
        ("UP", a.auth_data(UV, None)),
        ("UV", a.auth_data(UP, None)),
        ("AT", a.auth_data(UP | UV | AT, None)),
        ("BS without BE", a.auth_data(UP | UV | BS, None)),
        ("bytes after the data", trailing),
        ("extensions not a map", not_a_map),
    ] {
        assert!(check_discover(with_auth_data(data)).is_err(), "{what}");
    }
}

#[test]
fn a_step_up_takes_its_own_handle_or_none() {
    let a = authenticator(Key::es384(4));
    let rp = rp();
    let assertion = |handle: Option<&[u8]>| {
        let mut v = signed(&a, &client("webauthn.get"), &a.auth_data(UP | UV, None));
        v["response"]["userHandle"] = handle.map_or(Value::Null, |h| json!(to_b64url(h)));
        read(v)
    };
    assert!(check(&rp, CHALLENGE, &assertion(None), Handle::Expect(&HANDLE)).is_ok());
    assert!(
        check(
            &rp,
            CHALLENGE,
            &assertion(Some(&HANDLE)),
            Handle::Expect(&HANDLE)
        )
        .is_ok()
    );
    assert!(
        check(
            &rp,
            CHALLENGE,
            &assertion(Some(&[8; 16])),
            Handle::Expect(&HANDLE)
        )
        .is_err()
    );
    assert!(check(&rp, CHALLENGE, &assertion(None), Handle::Discover).is_err());
}

#[test]
fn after_the_signature_the_counter_grows_and_backup_eligibility_stays() {
    let mut a = authenticator(Key::ml_dsa(ML_DSA_44, 3));
    let verify = |a: &Authenticator, flags: u8, stored: Row| {
        let checked = check_discover(signed(
            a,
            &client("webauthn.get"),
            &a.auth_data(flags, None),
        ))
        .unwrap();
        verify_once(&checked, Some(&stored))
    };
    a.counter = 0;
    assert_eq!(
        verify(&a, UP | UV | BE, row(&a, 0, true)),
        Ok(Verified {
            counter: 0,
            backup_state: false
        })
    );
    assert_eq!(
        verify(&a, UP | UV | BE, row(&a, 3, true)),
        Err(Rejected),
        "a counter that stops at 0"
    );
    a.counter = 5;
    assert_eq!(
        verify(&a, UP | UV | BE | BS, row(&a, 4, true)),
        Ok(Verified {
            counter: 5,
            backup_state: true
        })
    );
    assert_eq!(
        verify(&a, UP | UV | BE | BS, row(&a, 0, true)),
        Ok(Verified {
            counter: 5,
            backup_state: true
        })
    );
    assert_eq!(
        verify(&a, UP | UV | BE, row(&a, 5, true)),
        Err(Rejected),
        "a replayed counter"
    );
    assert_eq!(
        verify(&a, UP | UV | BE, row(&a, 9, true)),
        Err(Rejected),
        "a counter that went back"
    );
    assert_eq!(
        verify(&a, UP | UV | BE, row(&a, 4, false)),
        Err(Rejected),
        "BE set later"
    );
    assert_eq!(
        verify(&a, UP | UV, row(&a, 4, true)),
        Err(Rejected),
        "BE cleared"
    );
}

#[test]
fn a_row_that_does_not_fit_fails_closed() {
    let mut a = authenticator(Key::es384(4));
    a.counter = 1;
    let checked = check_discover(signed(
        &a,
        &client("webauthn.get"),
        &a.auth_data(UP | UV | BE | BS, None),
    ))
    .unwrap();
    assert!(verify_once(&checked, Some(&row(&a, 0, true))).is_ok());
    assert_eq!(verify_once(&checked, None), Err(Rejected));
    let mut other_alg = row(&a, 0, true);
    other_alg.algorithm = ML_DSA_44 as i32;
    assert_eq!(
        verify_once(&checked, Some(&other_alg)),
        Err(Rejected),
        "the column and the key disagree"
    );
    let mut unreadable = row(&a, 0, true);
    unreadable.passkey = None;
    assert_eq!(verify_once(&checked, Some(&unreadable)), Err(Rejected));
    // a key of a banned curve, stored under an allowed algorithm column
    let es256 = Authenticator::new(Key::es256(), ORIGIN);
    let mut banned = row(&a, 0, true);
    banned.passkey.as_mut().unwrap().public_key_cose = to_b64url(&es256.key.cose());
    assert_eq!(banned.algorithm, ES384 as i32);
    assert_eq!(verify_once(&checked, Some(&banned)), Err(Rejected));
    // another key of the same algorithm: the signature fails
    let stranger = authenticator(Key::es384(5));
    assert_eq!(
        verify_once(&checked, Some(&row(&stranger, 0, true))),
        Err(Rejected)
    );
}
