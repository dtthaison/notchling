use serde_json::json;

use super::repo_form::{check, request, FormError};

#[test]
fn a_good_repository_and_folder_pass_trimmed() {
    assert_eq!(
        check("  octo/hello.rs ", " /Users/me/code/hello "),
        Ok((
            "octo/hello.rs".to_owned(),
            "/Users/me/code/hello".to_owned()
        ))
    );
}

#[test]
fn an_empty_field_is_missing() {
    assert_eq!(check("", "/a"), Err(FormError::Missing));
    assert_eq!(check("o/r", "   "), Err(FormError::Missing));
}

#[test]
fn a_repository_must_be_owner_slash_name() {
    for bad in [
        "octo",
        "octo/",
        "/hello",
        "-octo/hello",
        "octo/he llo",
        "octo/hello/extra",
        "octo/..",
        "https://github.com/octo/hello",
    ] {
        assert_eq!(check(bad, "/a"), Err(FormError::Repo), "{bad}");
    }
}

#[test]
fn a_folder_must_be_a_clean_full_path() {
    for bad in [
        "code/hello",
        "~/code",
        "./x",
        "/a\nb",
        "/a\u{0}b",
        "/a/../b",
    ] {
        assert_eq!(check("o/r", bad), Err(FormError::Root), "{bad:?}");
    }
    assert_eq!(
        check("o/r", &format!("/{}", "x".repeat(1100))),
        Err(FormError::Root)
    );
}

#[test]
fn every_error_has_its_own_plain_word() {
    let words = [
        FormError::Missing.word(),
        FormError::Repo.word(),
        FormError::Root.word(),
    ];
    assert!(words.iter().all(|w| !w.is_empty()));
    assert_ne!(words[0], words[1]);
    assert_ne!(words[1], words[2]);
}

#[test]
fn the_request_is_the_apps_projects_set() {
    let r = request("notchling", "octo/hello", "/w");
    assert_eq!(r.op, "projects.set");
    assert_eq!(
        r.args,
        json!({"project": "notchling", "repo": "octo/hello", "root": "/w"})
    );
}
