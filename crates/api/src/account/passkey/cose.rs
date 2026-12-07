//! BoothDex's single parser for a credential's public COSE key (RFC 9052, RFC 9964 for ML-DSA), at registration and
//! on every read from the database, and the one signature check per assertion.
//!
//! Only `ALLOWED_COSE_ALGS` exist here: every 256-bit elliptic curve (ES256 -7, ESP256 -9, EdDSA -8, Ed25519 -19) is
//! `Unsupported` before any key or signature is decoded (owner, 2026-12-07). A key is the exact canonical label
//! sequence of its algorithm, nothing more: no other label, no duplicate, no bytes after it.

use rsa::BoxedUint;
use sha2::Sha256;

use super::cbor::{self, Value};

pub(crate) const ML_DSA_87: i64 = -50;
pub(crate) const ML_DSA_65: i64 = -49;
pub(crate) const ML_DSA_44: i64 = -48;
pub(crate) const ES384: i64 = -35;
pub(crate) const RS256: i64 = -257;
/// The algorithms a passkey may use, in the order registration offers them (`pubKeyCredParams`).
pub(crate) const ALLOWED_COSE_ALGS: [i64; 5] = [ML_DSA_87, ML_DSA_65, ML_DSA_44, ES384, RS256];

const KTY_EC2: i64 = 2;
const KTY_RSA: i64 = 3;
const KTY_AKP: i64 = 7;
const CRV_P384: i64 = 2;
const RSA_BITS: std::ops::RangeInclusive<usize> = 2048..=4096;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CoseError {
    Malformed,
    /// an algorithm outside `ALLOWED_COSE_ALGS`
    Unsupported,
}

/// A parsed public key; decoding it into a verifying key is left to `prepare`, which runs only once a signature fits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PublicKey {
    MlDsa { alg: i64, key: Vec<u8> },
    Es384 { point: Vec<u8> },
    Rs256 { n: Vec<u8>, e: Vec<u8> },
}

fn ml_dsa_key_len(alg: i64) -> Option<usize> {
    match alg {
        ML_DSA_87 => Some(2592),
        ML_DSA_65 => Some(1952),
        ML_DSA_44 => Some(1312),
        _ => None,
    }
}

/// The ML-DSA signature length of each parameter set (FIPS 204, Table 2).
pub(crate) fn ml_dsa_sig_len(alg: i64) -> Option<usize> {
    match alg {
        ML_DSA_87 => Some(4627),
        ML_DSA_65 => Some(3309),
        ML_DSA_44 => Some(2420),
        _ => None,
    }
}

/// The labels of `map` with their values, if they are exactly `labels` in that order.
fn exact<'m, 'a>(
    map: &'m [(Value<'a>, Value<'a>)],
    labels: &[i64],
) -> Result<Vec<&'m Value<'a>>, CoseError> {
    let fits = map.len() == labels.len()
        && map
            .iter()
            .zip(labels)
            .all(|((k, _), l)| *k == Value::Int(i128::from(*l)));
    if fits {
        Ok(map.iter().map(|(_, v)| v).collect())
    } else {
        Err(CoseError::Malformed)
    }
}

fn bytes<'a>(v: &Value<'a>) -> Result<&'a [u8], CoseError> {
    match v {
        Value::Bytes(b) => Ok(b),
        _ => Err(CoseError::Malformed),
    }
}

/// Parses `input` as one of the allowed keys. The algorithm is read first, so a key of any other algorithm is
/// `Unsupported` whatever else is wrong with it.
pub(crate) fn parse(input: &[u8]) -> Result<PublicKey, CoseError> {
    let value = cbor::decode_all(input).map_err(|_| CoseError::Malformed)?;
    let Value::Map(map) = &value else {
        return Err(CoseError::Malformed);
    };
    let alg = match value.get(&Value::Int(3)) {
        Some(Value::Int(alg)) => i64::try_from(*alg).map_err(|_| CoseError::Unsupported)?,
        _ => return Err(CoseError::Malformed),
    };
    if !ALLOWED_COSE_ALGS.contains(&alg) {
        return Err(CoseError::Unsupported);
    }
    let int = |v: &Value<'_>, want: i64| {
        if *v == Value::Int(i128::from(want)) {
            Ok(())
        } else {
            Err(CoseError::Malformed)
        }
    };
    match alg {
        ES384 => {
            let v = exact(map, &[1, 3, -1, -2, -3])?;
            int(v[0], KTY_EC2)?;
            int(v[2], CRV_P384)?;
            let (x, y) = (bytes(v[3])?, bytes(v[4])?);
            if x.len() != 48 || y.len() != 48 {
                return Err(CoseError::Malformed);
            }
            let point = [&[4u8][..], x, y].concat();
            p384::PublicKey::from_sec1_bytes(&point).map_err(|_| CoseError::Malformed)?;
            Ok(PublicKey::Es384 { point })
        }
        RS256 => {
            let v = exact(map, &[1, 3, -1, -2])?;
            int(v[0], KTY_RSA)?;
            let (n, e) = (bytes(v[2])?, bytes(v[3])?);
            let bits = n
                .first()
                .map_or(0, |top| n.len() * 8 - top.leading_zeros() as usize);
            let odd = |b: &[u8]| b.last().is_some_and(|low| low & 1 == 1);
            let exponent = e.iter().fold(0u64, |acc, b| acc << 8 | u64::from(*b));
            let e_ok = (1..=4).contains(&e.len()) && e[0] != 0 && odd(e) && exponent >= 3;
            if n.first() == Some(&0) || !RSA_BITS.contains(&bits) || !odd(n) || !e_ok {
                return Err(CoseError::Malformed);
            }
            Ok(PublicKey::Rs256 {
                n: n.to_vec(),
                e: e.to_vec(),
            })
        }
        _ => {
            let v = exact(map, &[1, 3, -1])?;
            int(v[0], KTY_AKP)?;
            let key = bytes(v[2])?;
            if Some(key.len()) != ml_dsa_key_len(alg) {
                return Err(CoseError::Malformed);
            }
            Ok(PublicKey::MlDsa {
                alg,
                key: key.to_vec(),
            })
        }
    }
}

impl PublicKey {
    pub(crate) fn alg(&self) -> i64 {
        match self {
            Self::MlDsa { alg, .. } => *alg,
            Self::Es384 { .. } => ES384,
            Self::Rs256 { .. } => RS256,
        }
    }

    /// The key as canonical CBOR, the form BoothDex stores: shortest heads, labels in canonical order.
    pub(crate) fn canonical(&self) -> Vec<u8> {
        fn ints(out: &mut Vec<u8>, pairs: &[(i64, i64)]) {
            for (label, value) in pairs {
                cbor::write_int(out, *label);
                cbor::write_int(out, *value);
            }
        }
        fn byte_strings(out: &mut Vec<u8>, pairs: &[(i64, &[u8])]) {
            for (label, value) in pairs {
                cbor::write_int(out, *label);
                cbor::write_bytes(out, value);
            }
        }
        let mut out = Vec::new();
        match self {
            Self::MlDsa { alg, key } => {
                cbor::write_map_head(&mut out, 3);
                ints(&mut out, &[(1, KTY_AKP), (3, *alg)]);
                byte_strings(&mut out, &[(-1, key)]);
            }
            Self::Es384 { point } => {
                cbor::write_map_head(&mut out, 5);
                ints(&mut out, &[(1, KTY_EC2), (3, ES384), (-1, CRV_P384)]);
                byte_strings(&mut out, &[(-2, &point[1..49]), (-3, &point[49..])]);
            }
            Self::Rs256 { n, e } => {
                cbor::write_map_head(&mut out, 4);
                ints(&mut out, &[(1, KTY_RSA), (3, RS256)]);
                byte_strings(&mut out, &[(-1, n), (-2, e)]);
            }
        }
        out
    }

    /// The verification of `sig` with this key, ready to run, when `sig` passes every check a verifier makes before
    /// its arithmetic: an ML-DSA signature that decodes (length, `z` bound, hint), a DER ES384 signature with
    /// `1 <= r, s < n`, an RS256 signature as long as the modulus and below it. `None` otherwise, and the caller runs
    /// the dummy of the signature's shape (assertion.rs), so either way one full verification runs.
    pub(crate) fn prepare(&self, sig: &[u8]) -> Option<Prepared> {
        match self {
            Self::MlDsa { alg, key } => Prepared::ml_dsa(*alg, key, sig),
            Self::Es384 { point } => {
                let sig = p384::ecdsa::Signature::from_der(sig).ok()?;
                let key = p384::ecdsa::VerifyingKey::from_sec1_bytes(point).ok()?;
                Some(Prepared::Es384(key, sig))
            }
            Self::Rs256 { n, e } => {
                // n has no leading zero byte (`parse`), so an equally long big-endian `sig` compares as an integer
                if sig.len() != n.len() || sig >= n.as_slice() {
                    return None;
                }
                let exponent = e.iter().fold(0u64, |acc, b| acc << 8 | u64::from(*b));
                let key = rsa::PublicKey::new_with_size_limits(
                    BoxedUint::from_be_slice_vartime(n),
                    BoxedUint::from(exponent),
                    RSA_BITS,
                )
                .ok()?;
                let sig = rsa::pkcs1v15::Signature::try_from(sig).ok()?;
                Some(Prepared::Rs256(
                    Box::new(rsa::pkcs1v15::VerifyingKey::new(key)),
                    sig,
                ))
            }
        }
    }
}

/// A decoded key and signature whose check runs the whole arithmetic of its algorithm.
pub(crate) enum Prepared {
    MlDsa87(
        Box<ml_dsa::VerifyingKey<ml_dsa::MlDsa87>>,
        Box<ml_dsa::Signature<ml_dsa::MlDsa87>>,
    ),
    MlDsa65(
        Box<ml_dsa::VerifyingKey<ml_dsa::MlDsa65>>,
        Box<ml_dsa::Signature<ml_dsa::MlDsa65>>,
    ),
    MlDsa44(
        Box<ml_dsa::VerifyingKey<ml_dsa::MlDsa44>>,
        Box<ml_dsa::Signature<ml_dsa::MlDsa44>>,
    ),
    Es384(p384::ecdsa::VerifyingKey, p384::ecdsa::Signature),
    Rs256(
        Box<rsa::pkcs1v15::VerifyingKey<Sha256>>,
        rsa::pkcs1v15::Signature,
    ),
}

#[cfg(test)]
thread_local! {
    /// The full verifications this thread ran, for the tests that require exactly one per assertion (assertion.rs).
    pub(crate) static FULL_MATH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

impl Prepared {
    fn ml_dsa(alg: i64, key: &[u8], sig: &[u8]) -> Option<Self> {
        type Decoded<P> = (Box<ml_dsa::VerifyingKey<P>>, Box<ml_dsa::Signature<P>>);
        fn decode<P: ml_dsa::MlDsaParams>(key: &[u8], sig: &[u8]) -> Option<Decoded<P>> {
            let sig = ml_dsa::Signature::<P>::try_from(sig).ok()?;
            let key = ml_dsa::EncodedVerifyingKey::<P>::try_from(key).ok()?;
            Some((Box::new(ml_dsa::VerifyingKey::decode(&key)), Box::new(sig)))
        }
        match alg {
            ML_DSA_87 => decode(key, sig).map(|(k, s)| Self::MlDsa87(k, s)),
            ML_DSA_65 => decode(key, sig).map(|(k, s)| Self::MlDsa65(k, s)),
            ML_DSA_44 => decode(key, sig).map(|(k, s)| Self::MlDsa44(k, s)),
            _ => None,
        }
    }

    /// Runs the verification over `msg`: one full verification, counted in tests.
    pub(crate) fn run(&self, msg: &[u8]) -> bool {
        #[cfg(test)]
        FULL_MATH.with(|n| n.set(n.get() + 1));
        use ml_dsa::signature::Verifier as _;
        match self {
            Self::MlDsa87(k, s) => k.verify(msg, s).is_ok(),
            Self::MlDsa65(k, s) => k.verify(msg, s).is_ok(),
            Self::MlDsa44(k, s) => k.verify(msg, s).is_ok(),
            Self::Es384(k, s) => k.verify(msg, s).is_ok(),
            Self::Rs256(k, s) => k.verify(msg, s).is_ok(),
        }
    }
}

#[cfg(test)]
#[path = "cose_tests.rs"]
mod tests;
