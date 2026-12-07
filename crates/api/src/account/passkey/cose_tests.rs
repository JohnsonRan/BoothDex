//! The COSE key parser: the five allowed algorithms in their exact canonical form, every 256-bit curve refused as
//! unsupported before anything else is read, and the pre-arithmetic checks of `prepare`.

use super::super::cbor;
use super::super::soft::Key;
use super::*;

/// A COSE map of `pairs`, each value an integer or a byte string, written in the given order.
fn map(pairs: &[(i64, Result<i64, &[u8]>)]) -> Vec<u8> {
    let mut out = Vec::new();
    cbor::write_map_head(&mut out, pairs.len());
    for (label, value) in pairs {
        cbor::write_int(&mut out, *label);
        match value {
            Ok(n) => cbor::write_int(&mut out, *n),
            Err(b) => cbor::write_bytes(&mut out, b),
        }
    }
    out
}

fn allowed() -> Vec<Key> {
    vec![
        Key::ml_dsa(ML_DSA_87, 1),
        Key::ml_dsa(ML_DSA_65, 2),
        Key::ml_dsa(ML_DSA_44, 3),
        Key::es384(4),
        Key::rs256(2048),
        Key::rs256(4096),
    ]
}

#[test]
fn every_allowed_key_parses_and_stays_canonical() {
    assert_eq!(ALLOWED_COSE_ALGS, [-50, -49, -48, -35, -257]);
    for key in allowed() {
        let bytes = key.cose();
        let parsed = parse(&bytes).unwrap();
        assert_eq!(parsed.alg(), key.alg());
        assert_eq!(parsed.canonical(), bytes, "{}", key.alg());
    }
}

#[test]
fn a_256_bit_curve_or_any_other_algorithm_is_unsupported_whatever_else_it_holds() {
    assert_eq!(parse(&Key::es256().cose()), Err(CoseError::Unsupported));
    assert_eq!(parse(&Key::ed25519().cose()), Err(CoseError::Unsupported));
    // the algorithm is read first: a key of these algorithms with nothing else valid is still `Unsupported`
    for alg in [-7, -8, -9, -19, -36, -37, -258, 1, 0, i64::from(i32::MIN)] {
        assert_eq!(
            parse(&map(&[(1, Ok(99)), (3, Ok(alg)), (-1, Err(b"x"))])),
            Err(CoseError::Unsupported),
            "{alg}"
        );
        assert_eq!(
            parse(&map(&[(3, Ok(alg))])),
            Err(CoseError::Unsupported),
            "{alg}"
        );
    }
    // without an integer algorithm there is nothing to support
    assert_eq!(
        parse(&map(&[(1, Ok(2)), (3, Err(b"alg"))])),
        Err(CoseError::Malformed)
    );
    assert_eq!(parse(&map(&[(1, Ok(2))])), Err(CoseError::Malformed));
}

#[test]
fn only_the_exact_label_sequence_of_each_algorithm_parses() {
    let PublicKey::Es384 { point } = Key::es384(4).public() else {
        unreachable!()
    };
    let (x, y) = (&point[1..49], &point[49..]);
    assert!(
        parse(&map(&[
            (1, Ok(2)),
            (3, Ok(ES384)),
            (-1, Ok(2)),
            (-2, Err(x)),
            (-3, Err(y))
        ]))
        .is_ok()
    );
    for refused in [
        // another order, a missing or an extra label, a wrong key type or curve
        map(&[
            (3, Ok(ES384)),
            (1, Ok(2)),
            (-1, Ok(2)),
            (-2, Err(x)),
            (-3, Err(y)),
        ]),
        map(&[(1, Ok(2)), (3, Ok(ES384)), (-1, Ok(2)), (-2, Err(x))]),
        map(&[
            (1, Ok(2)),
            (3, Ok(ES384)),
            (-1, Ok(2)),
            (-2, Err(x)),
            (-3, Err(y)),
            (-4, Err(b"d")),
        ]),
        map(&[
            (1, Ok(2)),
            (2, Err(b"kid")),
            (3, Ok(ES384)),
            (-1, Ok(2)),
            (-2, Err(x)),
            (-3, Err(y)),
        ]),
        map(&[
            (1, Ok(3)),
            (3, Ok(ES384)),
            (-1, Ok(2)),
            (-2, Err(x)),
            (-3, Err(y)),
        ]),
        map(&[
            (1, Ok(2)),
            (3, Ok(ES384)),
            (-1, Ok(1)),
            (-2, Err(x)),
            (-3, Err(y)),
        ]),
        // a coordinate of another length, or a point off the curve
        map(&[
            (1, Ok(2)),
            (3, Ok(ES384)),
            (-1, Ok(2)),
            (-2, Err(&x[1..])),
            (-3, Err(y)),
        ]),
        map(&[
            (1, Ok(2)),
            (3, Ok(ES384)),
            (-1, Ok(2)),
            (-2, Err(x)),
            (-3, Err(x)),
        ]),
    ] {
        assert_eq!(parse(&refused), Err(CoseError::Malformed), "{refused:02x?}");
    }
    // a duplicate label, and bytes after the map
    let mut duplicate = map(&[
        (1, Ok(7)),
        (3, Ok(ML_DSA_44)),
        (-1, Err(&[0; 1312])),
        (-1, Err(&[0; 1312])),
    ]);
    assert_eq!(parse(&duplicate), Err(CoseError::Malformed));
    duplicate = Key::ml_dsa(ML_DSA_44, 3).cose();
    duplicate.push(0);
    assert_eq!(parse(&duplicate), Err(CoseError::Malformed));
    // an ML-DSA key of another parameter set's length, or under the EC2 key type
    assert_eq!(
        parse(&map(&[
            (1, Ok(7)),
            (3, Ok(ML_DSA_87)),
            (-1, Err(&[0; 1952]))
        ])),
        Err(CoseError::Malformed)
    );
    assert_eq!(
        parse(&map(&[
            (1, Ok(2)),
            (3, Ok(ML_DSA_44)),
            (-1, Err(&[0; 1312]))
        ])),
        Err(CoseError::Malformed)
    );
}

#[test]
fn an_rsa_key_has_2048_to_4096_bits_and_a_plain_odd_exponent() {
    let PublicKey::Rs256 { n, e } = Key::rs256(2048).public() else {
        unreachable!()
    };
    let rsa = |n: &[u8], e: &[u8]| {
        parse(&map(&[
            (1, Ok(3)),
            (3, Ok(RS256)),
            (-1, Err(n)),
            (-2, Err(e)),
        ]))
    };
    assert!(rsa(&n, &e).is_ok());
    let short = &n[1..];
    // 4097 bits, odd
    let long = [&[1][..], &[0; 511][..], &[1][..]].concat();
    let mut even = n.clone();
    *even.last_mut().unwrap() &= 0xfe;
    let leading_zero = [&[0][..], &n[..]].concat();
    for (n, e) in [
        (&[][..], &e[..]),
        (short, &e[..]),
        (&long[..], &e[..]),
        (&even[..], &e[..]),
        (&leading_zero[..], &e[..]),
    ] {
        assert_eq!(rsa(n, e), Err(CoseError::Malformed));
    }
    let n = &n[..];
    for e in [
        &[][..],
        &[0, 1, 0, 1][..],
        &[1, 0, 0][..],
        &[1][..],
        &[2][..],
        &[1, 0, 0, 0, 1][..],
    ] {
        assert_eq!(rsa(n, e), Err(CoseError::Malformed), "{e:?}");
    }
    assert!(rsa(n, &[3]).is_ok());
    assert!(rsa(n, &[0xff, 0xff, 0xff, 0xff]).is_ok());
}

#[test]
fn prepare_refuses_what_a_verifier_would_refuse_before_its_arithmetic() {
    let msg = b"signed";
    for key in allowed() {
        let public = key.public();
        let sig = key.sign(msg);
        assert!(public.prepare(&sig).unwrap().run(msg), "{}", key.alg());
        assert!(
            !public.prepare(&sig).unwrap().run(b"other"),
            "{}",
            key.alg()
        );
        assert!(
            public.prepare(&sig[..sig.len() - 1]).is_none(),
            "{}: a signature one byte short",
            key.alg()
        );
    }
    // RS256: a signature not below the modulus
    let rsa = Key::rs256(2048).public();
    let PublicKey::Rs256 { n, .. } = &rsa else {
        unreachable!()
    };
    assert!(rsa.prepare(n).is_none());
    assert!(rsa.prepare(&vec![0xff; n.len()]).is_none());
    // ES384: malformed DER, and r = 0
    let es = Key::es384(4).public();
    assert!(
        es.prepare(&[0x30, 0x06, 0x02, 0x01, 0x01, 0x02, 0x01])
            .is_none()
    );
    assert!(
        es.prepare(&[0x30, 0x06, 0x02, 0x01, 0x00, 0x02, 0x01, 0x01])
            .is_none()
    );
    // ML-DSA: the right length with a `z` out of bounds
    let ml = Key::ml_dsa(ML_DSA_44, 3);
    let mut bad = ml.sign(msg);
    bad[40..1000].fill(0xff);
    assert!(ml.public().prepare(&bad).is_none());
}

#[test]
fn each_run_counts_one_full_verification() {
    let key = Key::ml_dsa(ML_DSA_65, 2);
    let prepared = key.public().prepare(&key.sign(b"m")).unwrap();
    let before = FULL_MATH.with(std::cell::Cell::get);
    prepared.run(b"m");
    prepared.run(b"x");
    assert_eq!(FULL_MATH.with(std::cell::Cell::get) - before, 2);
}
