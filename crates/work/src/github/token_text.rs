use super::types::Error;

const MAX: usize = 4096;

pub(super) fn check(text: &str) -> Result<(), Error> {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"_-.~+/=".contains(&b);
    if (1..=MAX).contains(&text.len()) && text.bytes().all(allowed) {
        return Ok(());
    }
    Err(Error::Unreadable("installation token"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::write_fake::{FAKE_OLD_TOKEN, FAKE_TOKEN};

    #[test]
    fn both_shapes_and_every_bearer_character_pass() {
        for text in [FAKE_TOKEN, FAKE_OLD_TOKEN, "a", "aZ09_-.~+/="] {
            assert_eq!(check(text), Ok(()), "{text}");
        }
        assert_eq!(check(&"a".repeat(MAX)), Ok(()));
    }

    #[test]
    fn anything_that_could_break_a_header_is_refused() {
        for bad in [
            " ", "\t", "\r", "\n", "\0", "\u{7f}", "\"", ",", ":", ";", "\\", "é",
        ] {
            for text in [
                bad.to_string(),
                format!("{FAKE_TOKEN}{bad}"),
                format!("{bad}{FAKE_TOKEN}"),
                format!("ghs_a{bad}b"),
            ] {
                assert_eq!(
                    check(&text),
                    Err(Error::Unreadable("installation token")),
                    "{text:?}"
                );
            }
        }
        assert!(check("").is_err());
        assert!(check(&"a".repeat(MAX + 1)).is_err());
    }
}
