//! A passkey's label, checked at the write boundary.

const MAX_CHARS: usize = 64;

/// The label to store: trimmed, 1 to 64 characters, and storable.
pub(crate) fn valid(label: &str) -> Option<String> {
    let trimmed = label.trim();
    let ok = (1..=MAX_CHARS).contains(&trimmed.chars().count()) && crate::error::storable(trimmed);
    ok.then(|| trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_labels_are_trimmed_and_bounds_checked() {
        for label in [
            "MacBook Air",
            "YubiKey 5 NFC",
            "1Password",
            "Pixel 9 (2026)",
            "4111 1111 1111 1111",
            "sk-abcdefghijklmnop",
            "Bearer abcdefghijklmnop.q",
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
