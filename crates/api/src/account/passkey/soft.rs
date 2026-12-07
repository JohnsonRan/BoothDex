//! A software authenticator for the tests: resident keys for every allowed algorithm (ML-DSA from FIPS 204 seeds,
//! ES384, RS256 from fixed test primes), and ES256 and Ed25519 only to prove they are refused. It answers the options
//! BoothDex sends the way a browser's `toJSON()` does, and lets a test change any part of the answer.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::cbor;
use super::cose::{ML_DSA_44, ML_DSA_65, ML_DSA_87, PublicKey};
use super::stored::{b64url, to_b64url};

pub(crate) const UP: u8 = 0x01;
pub(crate) const UV: u8 = 0x04;
pub(crate) const BE: u8 = 0x08;
pub(crate) const BS: u8 = 0x10;
pub(crate) const AT: u8 = 0x40;

pub(crate) enum Key {
    MlDsa87(Box<ml_dsa::SigningKey<ml_dsa::MlDsa87>>),
    MlDsa65(Box<ml_dsa::SigningKey<ml_dsa::MlDsa65>>),
    MlDsa44(Box<ml_dsa::SigningKey<ml_dsa::MlDsa44>>),
    Es384(p384::ecdsa::SigningKey),
    Rs256(Box<rsa::pkcs1v15::SigningKey<Sha256>>, rsa::PublicKey),
    Es256(p256::ecdsa::SigningKey),
    Ed25519(ed25519_dalek::SigningKey),
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

impl Key {
    pub(crate) fn ml_dsa(alg: i64, seed: u8) -> Self {
        let seed = [seed; 32].into();
        match alg {
            ML_DSA_87 => Self::MlDsa87(Box::new(ml_dsa::SigningKey::from_seed(&seed))),
            ML_DSA_65 => Self::MlDsa65(Box::new(ml_dsa::SigningKey::from_seed(&seed))),
            ML_DSA_44 => Self::MlDsa44(Box::new(ml_dsa::SigningKey::from_seed(&seed))),
            _ => unreachable!(),
        }
    }

    pub(crate) fn es384(seed: u8) -> Self {
        Self::Es384(p384::ecdsa::SigningKey::from_bytes(&[seed; 48].into()).unwrap())
    }

    /// An RSA key of `bits` from fixtures/rsa_test_primes.txt: 2048, 2304, 3072, 3584 or 4096.
    pub(crate) fn rs256(bits: usize) -> Self {
        let line = include_str!("fixtures/rsa_test_primes.txt")
            .lines()
            .find(|l| l.starts_with(&format!("{bits} ")))
            .unwrap();
        let parts: Vec<&str> = line.split(' ').collect();
        let int = |h: &str| rsa::BoxedUint::from_be_slice_vartime(&hex(h));
        let private =
            rsa::PrivateKey::from_p_q(int(parts[1]), int(parts[2]), rsa::BoxedUint::from(65537u32))
                .unwrap();
        let public = private.to_public_key();
        Self::Rs256(Box::new(rsa::pkcs1v15::SigningKey::new(private)), public)
    }

    pub(crate) fn es256() -> Self {
        Self::Es256(p256::ecdsa::SigningKey::from_bytes(&[5; 32].into()).unwrap())
    }

    pub(crate) fn ed25519() -> Self {
        Self::Ed25519(ed25519_dalek::SigningKey::from_bytes(&[3; 32]))
    }

    /// The public key, for an allowed algorithm.
    pub(crate) fn public(&self) -> PublicKey {
        use rsa::traits::PublicKeyParts as _;
        match self {
            Self::MlDsa87(k) => PublicKey::MlDsa {
                alg: ML_DSA_87,
                key: k.expanded_key().verifying_key().encode().to_vec(),
            },
            Self::MlDsa65(k) => PublicKey::MlDsa {
                alg: ML_DSA_65,
                key: k.expanded_key().verifying_key().encode().to_vec(),
            },
            Self::MlDsa44(k) => PublicKey::MlDsa {
                alg: ML_DSA_44,
                key: k.expanded_key().verifying_key().encode().to_vec(),
            },
            Self::Es384(k) => PublicKey::Es384 {
                point: k.verifying_key().to_sec1_point(false).as_bytes().to_vec(),
            },
            Self::Rs256(_, public) => PublicKey::Rs256 {
                n: public.n_bytes().to_vec(),
                e: public.e_bytes().to_vec(),
            },
            Self::Es256(_) | Self::Ed25519(_) => panic!("BoothDex accepts no 256-bit curve"),
        }
    }

    /// The COSE key an authenticator sends, in canonical form; the 256-bit curves' too.
    pub(crate) fn cose(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut put = |pairs: &[(i64, Result<i64, &[u8]>)]| {
            cbor::write_map_head(&mut out, pairs.len());
            for (label, value) in pairs {
                cbor::write_int(&mut out, *label);
                match value {
                    Ok(n) => cbor::write_int(&mut out, *n),
                    Err(b) => cbor::write_bytes(&mut out, b),
                }
            }
        };
        match self {
            Self::Es256(k) => {
                let point = k.verifying_key().to_sec1_point(false);
                let p = point.as_bytes();
                put(&[
                    (1, Ok(2)),
                    (3, Ok(-7)),
                    (-1, Ok(1)),
                    (-2, Err(&p[1..33])),
                    (-3, Err(&p[33..])),
                ]);
            }
            Self::Ed25519(k) => put(&[
                (1, Ok(1)),
                (3, Ok(-8)),
                (-1, Ok(6)),
                (-2, Err(k.verifying_key().as_bytes())),
            ]),
            _ => return self.public().canonical(),
        }
        out
    }

    pub(crate) fn alg(&self) -> i64 {
        match self {
            Self::Es256(_) => -7,
            Self::Ed25519(_) => -8,
            _ => self.public().alg(),
        }
    }

    pub(crate) fn sign(&self, msg: &[u8]) -> Vec<u8> {
        match self {
            Self::MlDsa87(k) => k
                .expanded_key()
                .sign_deterministic(msg, &[])
                .unwrap()
                .encode()
                .to_vec(),
            Self::MlDsa65(k) => k
                .expanded_key()
                .sign_deterministic(msg, &[])
                .unwrap()
                .encode()
                .to_vec(),
            Self::MlDsa44(k) => k
                .expanded_key()
                .sign_deterministic(msg, &[])
                .unwrap()
                .encode()
                .to_vec(),
            Self::Es384(k) => {
                let sig: p384::ecdsa::Signature = p384::ecdsa::signature::Signer::sign(k, msg);
                sig.to_der().to_bytes().to_vec()
            }
            Self::Rs256(k, _) => {
                use rsa::signature::SignatureEncoding as _;
                rsa::signature::Signer::sign(k.as_ref(), msg).to_vec()
            }
            Self::Es256(k) => {
                let sig: p256::ecdsa::Signature = p256::ecdsa::signature::Signer::sign(k, msg);
                sig.to_der().to_bytes().to_vec()
            }
            Self::Ed25519(k) => ed25519_dalek::Signer::sign(k, msg).to_bytes().to_vec(),
        }
    }
}

/// One resident credential on the authenticator.
pub(crate) struct Authenticator {
    pub(crate) key: Key,
    pub(crate) credential_id: Vec<u8>,
    /// the `user.id` of the registration options
    pub(crate) user_handle: Vec<u8>,
    pub(crate) counter: u32,
    pub(crate) flags: u8,
    pub(crate) origin: String,
    pub(crate) rp_id: String,
}

impl Authenticator {
    pub(crate) fn new(key: Key, origin: &str) -> Self {
        let mut credential_id = vec![0u8; 32];
        getrandom::fill(&mut credential_id).unwrap();
        let rp_id = origin
            .split("://")
            .nth(1)
            .unwrap()
            .split(':')
            .next()
            .unwrap()
            .to_owned();
        Self {
            key,
            credential_id,
            user_handle: Vec::new(),
            counter: 0,
            flags: UP | UV | BE | BS,
            origin: origin.into(),
            rp_id,
        }
    }

    pub(crate) fn client_data(&self, kind: &str, challenge: &str) -> Vec<u8> {
        json!({ "type": kind, "challenge": challenge, "origin": self.origin, "crossOrigin": false })
            .to_string()
            .into_bytes()
    }

    /// Authenticator data with `flags`, the counter and, when given, the attested credential data and its COSE key.
    pub(crate) fn auth_data(&self, flags: u8, cose: Option<&[u8]>) -> Vec<u8> {
        let mut out = Sha256::digest(self.rp_id.as_bytes()).to_vec();
        out.push(flags);
        out.extend(self.counter.to_be_bytes());
        if let Some(cose) = cose {
            out.extend([0u8; 16]);
            out.extend((self.credential_id.len() as u16).to_be_bytes());
            out.extend(&self.credential_id);
            out.extend(cose);
        }
        out
    }

    /// An attestation object of format `fmt` with the encoded `att_stmt` map.
    pub(crate) fn attestation(fmt: &str, att_stmt: &[u8], auth_data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        cbor::write_map_head(&mut out, 3);
        cbor::write_text(&mut out, "fmt");
        cbor::write_text(&mut out, fmt);
        cbor::write_text(&mut out, "attStmt");
        out.extend(att_stmt);
        cbor::write_text(&mut out, "authData");
        cbor::write_bytes(&mut out, auth_data);
        out
    }

    /// `toJSON()` of a new credential for the registration `options` (a `Ceremony`'s `options`), with `none`
    /// attestation.
    pub(crate) fn register(&mut self, options: &Value) -> Value {
        self.user_handle = b64url(options["user"]["id"].as_str().unwrap()).unwrap();
        let client_data =
            self.client_data("webauthn.create", options["challenge"].as_str().unwrap());
        let auth_data = self.auth_data(self.flags | AT, Some(&self.key.cose()));
        self.registration_json(
            &client_data,
            &Self::attestation("none", &[0xa0], &auth_data),
        )
    }

    pub(crate) fn registration_json(&self, client_data: &[u8], attestation: &[u8]) -> Value {
        let id = to_b64url(&self.credential_id);
        json!({
            "id": id, "rawId": id, "type": "public-key", "authenticatorAttachment": "platform", "clientExtensionResults": {},
            "response": { "clientDataJSON": to_b64url(client_data), "attestationObject": to_b64url(attestation), "transports": ["internal", "hybrid"] },
        })
    }

    /// `toJSON()` of an assertion for the request `options`; the counter grows by one.
    pub(crate) fn assert(&mut self, options: &Value) -> Value {
        self.counter += 1;
        let client_data = self.client_data("webauthn.get", options["challenge"].as_str().unwrap());
        let auth_data = self.auth_data(self.flags, None);
        self.assertion_json(&client_data, &auth_data)
    }

    pub(crate) fn assertion_json(&self, client_data: &[u8], auth_data: &[u8]) -> Value {
        let signature = self
            .key
            .sign(&[auth_data, &Sha256::digest(client_data)].concat());
        let id = to_b64url(&self.credential_id);
        json!({
            "id": id, "rawId": id, "type": "public-key", "clientExtensionResults": {},
            "response": {
                "clientDataJSON": to_b64url(client_data), "authenticatorData": to_b64url(auth_data),
                "signature": to_b64url(&signature), "userHandle": to_b64url(&self.user_handle),
            },
        })
    }
}

/// An authenticator of each allowed algorithm, RSA at the three standard sizes and two others.
pub(crate) fn every_allowed(origin: &str) -> Vec<Authenticator> {
    [
        Key::ml_dsa(ML_DSA_87, 1),
        Key::ml_dsa(ML_DSA_65, 2),
        Key::ml_dsa(ML_DSA_44, 3),
        Key::es384(4),
        Key::rs256(2048),
        Key::rs256(2304),
        Key::rs256(3072),
        Key::rs256(3584),
        Key::rs256(4096),
    ]
    .into_iter()
    .map(|key| Authenticator::new(key, origin))
    .collect()
}
