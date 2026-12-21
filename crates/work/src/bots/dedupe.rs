use notchling_engine::bridge::net::crypto::sha256_hex;

pub const KEY_BYTES: usize = 128;
const REF_BYTES: usize = 80;

pub fn fold(text: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    out
}

pub fn key_of(subject: Option<(&str, &str)>, title: &str, paths: &[String]) -> String {
    if let Some((kind, reference)) = subject {
        let mut key = format!("{}:{}", kind.trim(), reference.trim());
        let mut end = REF_BYTES.min(key.len());
        while !key.is_char_boundary(end) {
            end -= 1;
        }
        key.truncate(end);
        return key;
    }
    let mut sorted: Vec<&str> = paths.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    sorted.dedup();
    let material = format!("{}\0{}", fold(title), sorted.join("\0"));
    format!("t:{}", &sha256_hex(material.as_bytes())[..24])
}

pub fn item_id(project: &str, key: &str, now: i64) -> String {
    let digest = sha256_hex(format!("{project}\0{key}\0{now}").as_bytes());
    format!("w-{}", &digest[..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_subject_names_the_key() {
        assert_eq!(key_of(Some(("issue", "12")), "x", &[]), "issue:12");
        assert_eq!(
            key_of(Some(("pr", " 7 ")), "other title", &["a".to_string()]),
            "pr:7"
        );
    }

    #[test]
    fn the_title_folds_and_the_paths_sort() {
        let a = key_of(None, "Fix  the THING!", &["b.rs".into(), "a.rs".into()]);
        let b = key_of(
            None,
            "fix the thing",
            &["a.rs".into(), "b.rs".into(), "a.rs".into()],
        );
        assert_eq!(a, b);
        assert!(a.starts_with("t:"));
        assert_ne!(a, key_of(None, "fix the thing", &["a.rs".into()]));
        assert!(a.len() <= KEY_BYTES);
    }

    #[test]
    fn a_long_subject_is_cut_on_a_character() {
        let long = "é".repeat(200);
        let key = key_of(Some(("issue", &long)), "", &[]);
        assert!(key.len() <= REF_BYTES);
    }

    #[test]
    fn the_id_changes_with_the_time_so_a_key_can_come_back() {
        assert_ne!(item_id("p", "k", 1), item_id("p", "k", 2));
        assert_eq!(item_id("p", "k", 1), item_id("p", "k", 1));
    }
}
