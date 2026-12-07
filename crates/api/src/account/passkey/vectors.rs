//! The dummy verifications an assertion runs when no stored key fits it, so a missing credential costs the same work
//! as a known one with a bad signature. They are public keys with signatures over `MESSAGE`, built into the binary
//! (`UPDATE_PASSKEY_VECTORS=1 cargo test -p api dummy_vectors` writes them from test keys); no key is generated at
//! startup. Each decodes and runs the whole arithmetic of its algorithm, which `dummy_vectors` checks.

use super::cose::{ML_DSA_44, ML_DSA_65, ML_DSA_87, Prepared, PublicKey};

/// The message the dummy signatures sign; an assertion's signed data is never this.
#[cfg(test)]
const MESSAGE: &[u8] = b"BoothDex passkey dummy verification";

/// Each file holds the public key, then the signature.
const ML_DSA_87_VECTOR: &[u8] = include_bytes!("vectors/ml_dsa_87.bin");
const ML_DSA_65_VECTOR: &[u8] = include_bytes!("vectors/ml_dsa_65.bin");
const ML_DSA_44_VECTOR: &[u8] = include_bytes!("vectors/ml_dsa_44.bin");
/// The SEC1 point (97 bytes), then the DER signature.
const ES384_VECTOR: &[u8] = include_bytes!("vectors/es384.bin");
/// The modulus, then a signature as long as it; the exponent is 65537.
const RS256_2048: &[u8] = include_bytes!("vectors/rs256_2048.bin");
const RS256_3072: &[u8] = include_bytes!("vectors/rs256_3072.bin");
const RS256_4096: &[u8] = include_bytes!("vectors/rs256_4096.bin");

fn vector(sig_len: usize) -> (PublicKey, &'static [u8]) {
    let ml_dsa = |alg: i64, bytes: &'static [u8]| {
        let split = bytes.len() - super::cose::ml_dsa_sig_len(alg).unwrap();
        (
            PublicKey::MlDsa {
                alg,
                key: bytes[..split].to_vec(),
            },
            &bytes[split..],
        )
    };
    let rsa = |bytes: &'static [u8]| {
        let (n, sig) = bytes.split_at(bytes.len() / 2);
        (
            PublicKey::Rs256 {
                n: n.to_vec(),
                e: vec![1, 0, 1],
            },
            sig,
        )
    };
    match sig_len {
        4627 => ml_dsa(ML_DSA_87, ML_DSA_87_VECTOR),
        3309 => ml_dsa(ML_DSA_65, ML_DSA_65_VECTOR),
        2420 => ml_dsa(ML_DSA_44, ML_DSA_44_VECTOR),
        256..=320 => rsa(RS256_2048),
        321..=448 => rsa(RS256_3072),
        449..=512 => rsa(RS256_4096),
        _ => (
            PublicKey::Es384 {
                point: ES384_VECTOR[..97].to_vec(),
            },
            &ES384_VECTOR[97..],
        ),
    }
}

/// The dummy for a signature `sig_len` bytes long, decoded anew for each assertion as a stored key would be.
pub(crate) fn dummy(sig_len: usize) -> Prepared {
    let (key, sig) = vector(sig_len);
    key.prepare(sig)
        .expect("the dummy vectors decode (dummy_vectors)")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::passkey::soft::Key;

    #[test]
    fn dummy_vectors() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/account/passkey/vectors");
        if std::env::var_os("UPDATE_PASSKEY_VECTORS").is_some() {
            for (file, key) in [
                ("ml_dsa_87.bin", Key::ml_dsa(ML_DSA_87, 0xd1)),
                ("ml_dsa_65.bin", Key::ml_dsa(ML_DSA_65, 0xd2)),
                ("ml_dsa_44.bin", Key::ml_dsa(ML_DSA_44, 0xd3)),
                ("es384.bin", Key::es384(0xd4)),
                ("rs256_2048.bin", Key::rs256(2048)),
                ("rs256_3072.bin", Key::rs256(3072)),
                ("rs256_4096.bin", Key::rs256(4096)),
            ] {
                let public = match key.public() {
                    PublicKey::MlDsa { key, .. } => key,
                    PublicKey::Es384 { point } => point,
                    PublicKey::Rs256 { n, .. } => n,
                };
                std::fs::write(
                    format!("{dir}/{file}"),
                    [public, key.sign(MESSAGE)].concat(),
                )
                .unwrap();
            }
            return;
        }
        // every shape a signature can have reaches one of them; each verifies its own message and nothing else
        for len in [
            4627, 3309, 2420, 256, 320, 321, 448, 449, 512, 0, 96, 104, 5000,
        ] {
            let dummy = dummy(len);
            assert!(
                dummy.run(MESSAGE),
                "the dummy for {len} bytes runs a valid verification"
            );
            assert!(!dummy.run(b"an assertion"), "{len}");
        }
    }
}
