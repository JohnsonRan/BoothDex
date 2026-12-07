//! A passkey's label, checked at the write boundary (crates/AGENTS.md "Sensitive values"). The rule matches the
//! database's backstop, `reject_sensitive_passkey_name` (migration 0036): a refused label is never stored, logged or
//! echoed in an answer.

const MAX_CHARS: usize = 64;

/// Token and key prefixes the label may not hold, each after the start or a character that is no ASCII letter or
/// digit, with how many of which characters must follow (`bearer` and `-----begin` are followed by white space).
const PREFIXES: [(&str, usize, &str); 8] = [
    ("sk-", 12, "_-"),
    ("github_pat_", 16, "_"),
    ("xox", 0, ""),
    ("gh", 0, ""),
    ("akia", 16, ""),
    ("eyj", 0, ""),
    ("bearer", 0, ""),
    ("-----begin", 0, ""),
];

fn run(s: &[u8], extra: &str) -> usize {
    s.iter()
        .take_while(|b| b.is_ascii_alphanumeric() || extra.as_bytes().contains(b))
        .count()
}

/// Whether `s` (lowercase ASCII view of the label) holds a token at `at`.
fn token_at(s: &[u8], at: usize) -> bool {
    let rest = &s[at..];
    PREFIXES.iter().any(|(prefix, min, extra)| {
        let Some(after) = rest.strip_prefix(prefix.as_bytes()) else {
            return false;
        };
        match *prefix {
            "gh" => {
                after.len() > 1
                    && b"pousr".contains(&after[0])
                    && after[1] == b'_'
                    && run(&after[2..], "") >= 16
            }
            "xox" => {
                after.len() > 1
                    && b"baprs".contains(&after[0])
                    && after[1] == b'-'
                    && run(&after[2..], "-") >= 10
            }
            "eyj" => {
                let body = run(after, "_-");
                body >= 8 && after[body..].starts_with(b".eyj")
            }
            "bearer" | "-----begin" => {
                let space = after.iter().take_while(|b| b.is_ascii_whitespace()).count();
                space > 0 && (*prefix == "-----begin" || run(&after[space..], "._-") >= 16)
            }
            "akia" => after.len() >= *min && after[..*min].iter().all(u8::is_ascii_alphanumeric),
            _ => run(after, extra) >= *min,
        }
    })
}

/// Whether the label looks like a secret, a token or a card number (13 to 19 digits in all).
pub(crate) fn sensitive(label: &str) -> bool {
    let lower = label.to_ascii_lowercase();
    let s = lower.as_bytes();
    let token =
        (0..s.len()).any(|i| (i == 0 || !s[i - 1].is_ascii_alphanumeric()) && token_at(s, i));
    let digits = label.chars().filter(char::is_ascii_digit).count();
    token || (13..=19).contains(&digits)
}

/// The label to store: trimmed, 1 to 64 characters, storable, and not sensitive.
pub(crate) fn valid(label: &str) -> Option<String> {
    let trimmed = label.trim();
    let ok = (1..=MAX_CHARS).contains(&trimmed.chars().count())
        && crate::error::storable(trimmed)
        && !sensitive(trimmed);
    ok.then(|| trimmed.to_owned())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The labels the database's trigger refuses, which the API refuses first (migration_tests.rs runs the same list
    /// against the trigger).
    pub(crate) const SENSITIVE: [&str; 12] = [
        "sk-abcdefghijklmnop",
        "my ghp_0123456789abcdefABCD",
        "github_pat_0123456789abcdef",
        "xoxb-0123456789",
        "AKIA0123456789ABCDEF",
        "eyJhbGciOiJIUzI1.eyJzdWIi",
        "Bearer abcdefghijklmnop.q",
        "-----BEGIN PRIVATE KEY",
        "4111 1111 1111 1111",
        "4111-1111-1111-1",
        "card 6011000990139424",
        "x 1234567890123456789",
    ];

    #[test]
    fn secrets_and_card_numbers_are_refused_and_ordinary_labels_kept() {
        for label in SENSITIVE {
            assert!(valid(label).is_none(), "{label}");
        }
        for label in [
            "MacBook Air",
            "YubiKey 5 NFC",
            "1Password",
            "Pixel 9 (2026)",
            "sk-short",
            "ghp_",
            "Bearer",
            "phone 0912 345 678",
            "ask-abcdefghijklmnop",
        ] {
            assert_eq!(valid(label).as_deref(), Some(label), "{label}");
        }
        assert_eq!(valid("  laptop  ").as_deref(), Some("laptop"));
        for bad in ["", "   ", "a\0b", &"x".repeat(65)] {
            assert!(valid(bad).is_none(), "{bad:?}");
        }
        assert!(valid(&"界".repeat(64)).is_some());
    }
}
