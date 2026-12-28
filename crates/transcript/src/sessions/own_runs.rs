pub const VERIFY_ROOT: &str = "notchling-bots-verify";
pub const REVIEW_ROOT: &str = "notchling-bots-review";

const TOKEN_LEN: usize = 32;

fn is_token(part: &str) -> bool {
    part.len() == TOKEN_LEN
        && part
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn is_own_run(folder: &str) -> bool {
    let mut parts = folder.split(['/', '\\']).filter(|part| !part.is_empty());
    while let Some(part) = parts.next() {
        if [VERIFY_ROOT, REVIEW_ROOT].contains(&part) {
            return parts.next().is_some_and(is_token);
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn a_folder_notchling_made_for_a_bots_run_is_its_own() {
        for folder in [
            format!("/var/folders/x/T/{VERIFY_ROOT}/{TOKEN}/empty"),
            format!("/private/var/folders/x/T/{REVIEW_ROOT}/{TOKEN}/empty"),
            format!("/w/{VERIFY_ROOT}/{TOKEN}"),
            format!("C:\\Users\\me\\Temp\\{VERIFY_ROOT}\\{TOKEN}\\empty"),
        ] {
            assert!(is_own_run(&folder), "{folder}");
        }
    }

    #[test]
    fn a_folder_of_the_users_is_never_an_own_run() {
        for folder in [
            String::new(),
            "/work/app".to_string(),
            format!("/work/{VERIFY_ROOT}"),
            format!("/work/{VERIFY_ROOT}/src"),
            format!("/work/{VERIFY_ROOT}/{}", &TOKEN[1..]),
            format!("/work/{VERIFY_ROOT}/{}", TOKEN.to_uppercase()),
            format!("/work/my-{VERIFY_ROOT}/{TOKEN}"),
            format!("/work/{TOKEN}/empty"),
        ] {
            assert!(!is_own_run(&folder), "{folder}");
        }
    }
}
