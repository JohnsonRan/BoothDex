//! Every path through `verify_once` runs exactly one full verification (`cose::FULL_MATH`), never none and never two:
//! a valid assertion, a bad signature, a missing credential, a row that does not fit, and each pre-arithmetic refusal.
//! The timings of a known and an unknown credential are printed for each algorithm and RSA size; they are a record,
//! not a constant-time claim.

use std::cell::Cell;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::RelyingParty;
use super::assertion::{Assertion, AssertionJson, Handle, Rejected, Verified, check, verify_once};
use super::cose::{ES384, FULL_MATH, ML_DSA_44, ML_DSA_65, ML_DSA_87, PublicKey, RS256};
use super::soft::{Authenticator, Key, every_allowed};
use super::stored::{Row, StoredPasskey, to_b64url};

const ORIGIN: &str = "http://localhost:3000";
const CHALLENGE: &[u8] = b"parity parity parity parity 0001";

fn options() -> Value {
    json!({ "challenge": to_b64url(CHALLENGE) })
}

fn prepared(a: &mut Authenticator) -> Value {
    a.user_handle = vec![7; 16];
    a.assert(&options())
}

/// The assertion `json` with its signature replaced by `signature`, through the public checks.
fn with_signature(json: &Value, signature: &[u8]) -> Assertion {
    let mut json = json.clone();
    json["response"]["signature"] = json!(to_b64url(signature));
    checked(json)
}

fn checked(json: Value) -> Assertion {
    let json: AssertionJson = serde_json::from_value(json).unwrap();
    check(
        &RelyingParty::from_site_url(ORIGIN).unwrap(),
        CHALLENGE,
        &json,
        Handle::Discover,
    )
    .unwrap()
}

fn row(key: &Key, algorithm: i64) -> Row {
    let passkey = StoredPasskey {
        public_key_cose: to_b64url(&key.cose()),
        aaguid: to_b64url(&[0; 16]),
        counter: 0,
        transports: vec![],
        backup_eligible: true,
        backup_state: true,
    };
    Row::new(1, algorithm as i32, passkey.json())
}

/// The verifications `verify_once` ran, which must be one, and its answer.
fn once(a: &Assertion, row: Option<&Row>) -> Result<Verified, Rejected> {
    let before = FULL_MATH.with(Cell::get);
    let answer = verify_once(a, row);
    assert_eq!(
        FULL_MATH.with(Cell::get) - before,
        1,
        "full verifications for one assertion"
    );
    answer
}

fn signature(json: &Value) -> Vec<u8> {
    super::stored::b64url(json["response"]["signature"].as_str().unwrap()).unwrap()
}

#[test]
fn every_path_runs_exactly_one_full_verification() {
    let stranger = Key::es384(9);
    for mut a in every_allowed(ORIGIN) {
        let alg = a.key.alg();
        let json = prepared(&mut a);
        let real = row(&a.key, alg);
        let good = checked(json.clone());
        assert!(once(&good, Some(&real)).is_ok(), "{alg}: valid");
        assert_eq!(
            once(&good, None),
            Err(Rejected),
            "{alg}: no such credential"
        );
        assert_eq!(
            once(
                &good,
                Some(&row(&a.key, if alg == ES384 { RS256 } else { ES384 }))
            ),
            Err(Rejected),
            "{alg}: column"
        );
        assert_eq!(
            once(&good, Some(&row(&stranger, ES384))),
            Err(Rejected),
            "{alg}: another key"
        );
        let mut unreadable = real.clone();
        unreadable.passkey = None;
        assert_eq!(
            once(&good, Some(&unreadable)),
            Err(Rejected),
            "{alg}: unreadable row"
        );
        // a signature of the right shape that does not verify: another message's
        let mut other = a.key.sign(b"another message");
        assert_eq!(
            once(&with_signature(&json, &other), Some(&real)),
            Err(Rejected),
            "{alg}: bad signature"
        );
        // and one a byte short, which no verifier decodes
        other = signature(&json);
        other.pop();
        assert_eq!(
            once(&with_signature(&json, &other), Some(&real)),
            Err(Rejected),
            "{alg}: short signature"
        );
        assert_eq!(
            once(&with_signature(&json, &other), None),
            Err(Rejected),
            "{alg}: short signature, no credential"
        );
    }
}

#[test]
fn each_pre_arithmetic_refusal_runs_the_dummy_of_its_shape() {
    for mut a in every_allowed(ORIGIN) {
        let json = prepared(&mut a);
        let real = row(&a.key, a.key.alg());
        let sig = signature(&json);
        match a.key.public() {
            PublicKey::Rs256 { n, .. } => {
                assert_eq!(
                    once(&with_signature(&json, &n), Some(&real)),
                    Err(Rejected),
                    "RSA: s = n"
                );
                assert_eq!(
                    once(&with_signature(&json, &vec![0xff; n.len()]), Some(&real)),
                    Err(Rejected),
                    "RSA: s > n"
                );
            }
            PublicKey::Es384 { .. } => {
                let malformed = [&[0x31][..], &sig[1..]].concat();
                assert_eq!(
                    once(&with_signature(&json, &malformed), Some(&real)),
                    Err(Rejected),
                    "ES384: not DER"
                );
                let zero_r = [0x30, 0x06, 0x02, 0x01, 0x00, 0x02, 0x01, 0x01];
                assert_eq!(
                    once(&with_signature(&json, &zero_r), Some(&real)),
                    Err(Rejected),
                    "ES384: r = 0"
                );
            }
            PublicKey::MlDsa { alg, .. } => {
                let mut bad = sig.clone();
                bad[40..1000].fill(0xff);
                assert_eq!(
                    once(&with_signature(&json, &bad), Some(&real)),
                    Err(Rejected),
                    "{alg}: z out of bounds"
                );
            }
        }
    }
}

#[test]
fn every_rs256_length_and_every_other_shape_reaches_a_full_dummy() {
    let mut a = Authenticator::new(Key::rs256(3072), ORIGIN);
    let json = prepared(&mut a);
    let real = row(&a.key, RS256);
    let lengths = (256..=512).chain([1, 95, 96, 104, 255, 513, 2419, 2420, 3309, 4627]);
    for len in lengths {
        let sig = vec![0x01; len];
        assert_eq!(
            once(&with_signature(&json, &sig), None),
            Err(Rejected),
            "{len} bytes, no credential"
        );
        assert_eq!(
            once(&with_signature(&json, &sig), Some(&real)),
            Err(Rejected),
            "{len} bytes, a 3072-bit key"
        );
    }
}

/// The median of five runs of `f`.
fn median(mut f: impl FnMut()) -> Duration {
    let mut runs: Vec<Duration> = (0..5)
        .map(|_| {
            let start = Instant::now();
            f();
            start.elapsed()
        })
        .collect();
    runs.sort();
    runs[2]
}

/// Prints, for each algorithm and RSA size, the time of a known credential with a bad signature next to an unknown
/// credential. An unknown credential runs the dummy of its signature's shape: RSA 2304 and 3584 run the 2048- and
/// 4096-bit dummies. The bound only catches a path that skipped its arithmetic, which `FULL_MATH` also does.
#[test]
fn known_and_unknown_credentials_take_comparable_time() {
    let mut table = Vec::new();
    for mut a in every_allowed(ORIGIN) {
        let json = prepared(&mut a);
        let real = row(&a.key, a.key.alg());
        let bad = with_signature(&json, &a.key.sign(b"another message"));
        let known = median(|| assert!(verify_once(&bad, Some(&real)).is_err()));
        let unknown = median(|| assert!(verify_once(&bad, None).is_err()));
        let name = match a.key.public() {
            PublicKey::MlDsa { alg: ML_DSA_87, .. } => "ML-DSA-87".to_owned(),
            PublicKey::MlDsa { alg: ML_DSA_65, .. } => "ML-DSA-65".to_owned(),
            PublicKey::MlDsa { alg: ML_DSA_44, .. } => "ML-DSA-44".to_owned(),
            PublicKey::MlDsa { .. } => unreachable!(),
            PublicKey::Es384 { .. } => "ES384".to_owned(),
            PublicKey::Rs256 { n, .. } => format!("RS256-{}", n.len() * 8),
        };
        let ratio = unknown.as_secs_f64() / known.as_secs_f64();
        table.push(format!(
            "{name:<10} known {known:>10.2?}  unknown {unknown:>10.2?}  unknown/known {ratio:.2}"
        ));
        assert!((0.2..5.0).contains(&ratio), "{name}: {ratio}");
    }
    eprintln!(
        "passkey verification timing (median of 5, this build):\n{}",
        table.join("\n")
    );
}
