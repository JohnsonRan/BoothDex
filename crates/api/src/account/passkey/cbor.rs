//! The subset of CBOR (RFC 8949) WebAuthn sends, read strictly, and the canonical form BoothDex stores COSE keys in.
//!
//! The reader takes definite lengths only, the shortest head for every integer and length, at most `MAX_DEPTH`
//! levels, no duplicate map key, and no tag or float; `decode_all` also refuses bytes after the item. Map key order is
//! not checked here: the COSE parser (cose.rs) requires the exact canonical label sequence of each algorithm itself.

const MAX_DEPTH: usize = 8;
/// More entries than any attestation object, COSE key or extension map holds.
const MAX_ENTRIES: u64 = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Value<'a> {
    Int(i128),
    Bytes(&'a [u8]),
    Text(&'a str),
    Array(Vec<Value<'a>>),
    Map(Vec<(Value<'a>, Value<'a>)>),
    Bool(bool),
    Null,
}

/// A CBOR item this reader does not accept; it carries no detail, as the caller refuses the whole request.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Malformed;

/// The one item `bytes` holds, with nothing after it.
pub(super) fn decode_all(bytes: &[u8]) -> Result<Value<'_>, Malformed> {
    let (value, used) = decode(bytes)?;
    if used == bytes.len() {
        Ok(value)
    } else {
        Err(Malformed)
    }
}

/// The first item of `bytes` and how many bytes it takes.
pub(super) fn decode(bytes: &[u8]) -> Result<(Value<'_>, usize), Malformed> {
    let mut at = 0;
    let value = item(bytes, &mut at, 0)?;
    Ok((value, at))
}

fn take<'a>(bytes: &'a [u8], at: &mut usize, n: usize) -> Result<&'a [u8], Malformed> {
    let end = at
        .checked_add(n)
        .filter(|end| *end <= bytes.len())
        .ok_or(Malformed)?;
    let out = &bytes[*at..end];
    *at = end;
    Ok(out)
}

/// The head's major type and argument; a longer head than the argument needs is refused.
fn head(bytes: &[u8], at: &mut usize) -> Result<(u8, u64), Malformed> {
    let first = take(bytes, at, 1)?[0];
    let (major, info) = (first >> 5, first & 0x1f);
    let (arg, min) = match info {
        0..=23 => return Ok((major, u64::from(info))),
        24 => (u64::from(take(bytes, at, 1)?[0]), 24),
        25 => (
            u64::from(u16::from_be_bytes(take(bytes, at, 2)?.try_into().unwrap())),
            0x100,
        ),
        26 => (
            u64::from(u32::from_be_bytes(take(bytes, at, 4)?.try_into().unwrap())),
            0x1_0000,
        ),
        27 => (
            u64::from_be_bytes(take(bytes, at, 8)?.try_into().unwrap()),
            0x1_0000_0000,
        ),
        _ => return Err(Malformed),
    };
    if arg < min {
        Err(Malformed)
    } else {
        Ok((major, arg))
    }
}

fn item<'a>(bytes: &'a [u8], at: &mut usize, depth: usize) -> Result<Value<'a>, Malformed> {
    if depth > MAX_DEPTH {
        return Err(Malformed);
    }
    let (major, arg) = head(bytes, at)?;
    let len = || usize::try_from(arg).map_err(|_| Malformed);
    Ok(match major {
        0 => Value::Int(i128::from(arg)),
        1 => Value::Int(-1 - i128::from(arg)),
        2 => Value::Bytes(take(bytes, at, len()?)?),
        3 => Value::Text(std::str::from_utf8(take(bytes, at, len()?)?).map_err(|_| Malformed)?),
        4 if arg <= MAX_ENTRIES => Value::Array(
            (0..arg)
                .map(|_| item(bytes, at, depth + 1))
                .collect::<Result<_, _>>()?,
        ),
        5 if arg <= MAX_ENTRIES => {
            let mut entries: Vec<(Value<'a>, Value<'a>)> = Vec::new();
            for _ in 0..arg {
                let key = item(bytes, at, depth + 1)?;
                if !matches!(key, Value::Int(_) | Value::Text(_))
                    || entries.iter().any(|(k, _)| *k == key)
                {
                    return Err(Malformed);
                }
                let value = item(bytes, at, depth + 1)?;
                entries.push((key, value));
            }
            Value::Map(entries)
        }
        7 => match arg {
            20 => Value::Bool(false),
            21 => Value::Bool(true),
            22 => Value::Null,
            _ => return Err(Malformed),
        },
        _ => return Err(Malformed),
    })
}

impl<'a> Value<'a> {
    /// The value of map key `key`.
    pub(super) fn get(&self, key: &Value<'_>) -> Option<&Value<'a>> {
        match self {
            Value::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

/// The canonical (shortest) head of an item of major type `major` with argument `arg`.
fn write_head(out: &mut Vec<u8>, major: u8, arg: u64) {
    let m = major << 5;
    match arg {
        0..=23 => out.push(m | arg as u8),
        24..=0xff => out.extend([m | 24, arg as u8]),
        0x100..=0xffff => {
            out.push(m | 25);
            out.extend((arg as u16).to_be_bytes());
        }
        0x1_0000..=0xffff_ffff => {
            out.push(m | 26);
            out.extend((arg as u32).to_be_bytes());
        }
        _ => {
            out.push(m | 27);
            out.extend(arg.to_be_bytes());
        }
    }
}

pub(super) fn write_int(out: &mut Vec<u8>, n: i64) {
    if n >= 0 {
        write_head(out, 0, n as u64)
    } else {
        write_head(out, 1, (-1 - n) as u64)
    }
}

pub(super) fn write_bytes(out: &mut Vec<u8>, b: &[u8]) {
    write_head(out, 2, b.len() as u64);
    out.extend(b);
}

#[cfg(test)]
pub(super) fn write_text(out: &mut Vec<u8>, s: &str) {
    write_head(out, 3, s.len() as u64);
    out.extend(s.as_bytes());
}

pub(super) fn write_map_head(out: &mut Vec<u8>, entries: usize) {
    write_head(out, 5, entries as u64);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reader_takes_canonical_definite_items_only() {
        // {1: 2, -1: h'00'}
        assert_eq!(
            decode_all(&[0xa2, 0x01, 0x02, 0x20, 0x41, 0x00]),
            Ok(Value::Map(vec![
                (Value::Int(1), Value::Int(2)),
                (Value::Int(-1), Value::Bytes(&[0]))
            ]))
        );
        for bad in [
            &[0x18, 0x05][..],               // 5 in a two-byte head
            &[0x5f, 0x41, 0x00, 0xff],       // indefinite-length bytes
            &[0xa2, 0x01, 0x02, 0x01, 0x03], // duplicate key
            &[0x01, 0x02],                   // a second item after the first
            &[0xc1, 0x01],                   // a tag
            &[0xf9, 0x3c, 0x00],             // a half-precision float
            &[0x42, 0x00],                   // bytes shorter than their length
            &[0xa1, 0x41, 0x00, 0x01],       // a byte-string key
        ] {
            assert_eq!(decode_all(bad), Err(Malformed), "{bad:02x?}");
        }
        let deep: Vec<u8> = std::iter::repeat_n(0x81, MAX_DEPTH + 1)
            .chain([0x00])
            .collect();
        assert_eq!(decode_all(&deep), Err(Malformed));
    }

    #[test]
    fn the_writer_uses_the_shortest_heads() {
        let mut out = Vec::new();
        write_map_head(&mut out, 2);
        write_int(&mut out, 3);
        write_int(&mut out, -257);
        write_int(&mut out, -1);
        write_bytes(&mut out, &[0; 24]);
        assert_eq!(&out[..6], [0xa2, 0x03, 0x39, 0x01, 0x00, 0x20]);
        assert_eq!(&out[6..8], [0x58, 24]);
        assert!(decode_all(&out).is_ok());
    }
}
