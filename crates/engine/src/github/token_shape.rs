use regex::Regex;
use std::sync::OnceLock;

pub const NEW_SHAPE: &str =
    r"(?:gh[pousr]|github_pat)_(?:[A-Za-z0-9_-]*_)?eyJ[A-Za-z0-9._~+/=-]{15,}[A-Za-z0-9_~+/=-]";

const STARTS: [&str; 6] = ["github_pat_", "ghp_", "gho_", "ghs_", "ghu_", "ghr_"];

const PLAIN_MIN: usize = 16;

pub fn new_at(text: &str) -> Option<usize> {
    static SHAPE: OnceLock<Option<Regex>> = OnceLock::new();
    SHAPE
        .get_or_init(|| Regex::new(NEW_SHAPE).ok())
        .as_ref()?
        .find(text)
        .map(|found| found.start())
}

pub fn plain_start(rest: &str) -> bool {
    STARTS
        .iter()
        .find_map(|start| rest.strip_prefix(start))
        .is_some_and(|body| {
            let run = body.bytes().take(PLAIN_MIN);
            run.take_while(u8::is_ascii_alphanumeric).count() == PLAIN_MIN
        })
}

pub fn find(run: &str) -> Option<(usize, &'static str)> {
    let bytes = run.as_bytes();
    let plain = run
        .char_indices()
        .map(|(at, _)| at)
        .find(|&at| (at == 0 || !bytes[at - 1].is_ascii_alphanumeric()) && plain_start(&run[at..]));
    let at = plain.into_iter().chain(new_at(run)).min()?;
    let start = STARTS.into_iter().find(|s| run[at..].starts_with(s))?;
    Some((at, start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_new_shape_is_found_wherever_it_starts() {
        let token = concat!("ghs", "_1234567_eyJGYWtlIjoiMSJ9.eyJNYWRl.U2ln-RmFrZQ");
        for before in ["", "n", "7", "_", "-", "u0022"] {
            let text = format!("{before}{token}");
            assert_eq!(new_at(&text), Some(before.len()), "{text}");
            assert_eq!(find(&text), Some((before.len(), "ghs_")), "{text}");
        }
        assert_eq!(
            find(concat!("ghu", "_eyJGYWtlIjoiMSJ9.eyJNYWRl.U2ln")),
            Some((0, "ghu_"))
        );
    }

    #[test]
    fn the_old_shape_is_found_after_anything_but_a_letter_or_a_digit() {
        let token = concat!("ghp", "_FakeToken0123456789");
        for before in ["", "_", "-", "/", "é"] {
            let text = format!("{before}{token}");
            assert_eq!(find(&text), Some((before.len(), "ghp_")), "{text}");
        }
        assert_eq!(find(&format!("n{token}")), None);
        assert_eq!(find(&token[..19]), None);
    }

    #[test]
    fn ordinary_names_are_no_token() {
        for name in [
            "ghr_v0.16.2_darwin_amd64.zip",
            "docs/ghp_migration/2026-notes.md",
            "docs/github_pat_notes.V2-2026-12-27.md",
            "ghs_installation_token_format",
            "laughs_monkeyJungle-and-more-ordinary-words",
        ] {
            assert_eq!(find(name), None, "{name}");
        }
    }
}
