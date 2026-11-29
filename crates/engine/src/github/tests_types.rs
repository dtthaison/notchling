use super::*;

#[test]
fn repositories_parse_and_print() {
    let repo = Repo::parse("Octo-Cat/hello_world.rs").unwrap();
    assert_eq!(repo.owner(), "Octo-Cat");
    assert_eq!(repo.name(), "hello_world.rs");
    assert_eq!(repo.full(), "Octo-Cat/hello_world.rs");
    assert_eq!(repo.to_string(), "Octo-Cat/hello_world.rs");
    assert_eq!(repo.path("pulls"), "repos/Octo-Cat/hello_world.rs/pulls");
}

#[test]
fn odd_repositories_are_refused() {
    let long_owner = format!("{}/x", "a".repeat(40));
    let long_name = format!("o/{}", "a".repeat(101));
    for bad in [
        "",
        "/",
        "o/",
        "/n",
        "o/n/x",
        "o n/x",
        "o/n?x",
        "o/n#1",
        "o/..",
        "o/.",
        "-o/n",
        "é/n",
        "o/é",
        &long_owner,
        &long_name,
    ] {
        assert!(Repo::parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn etags_are_plain_printable_text() {
    assert!(Etag::new("W/\"abc\"").is_some());
    assert!(Etag::new("").is_none());
    assert!(Etag::new("a\r\nX-Evil: 1").is_none());
    assert!(Etag::new(&"a".repeat(201)).is_none());
    assert!(Etag::new("é").is_none());
}

#[test]
fn etags_round_trip_through_json() {
    let etag = Etag::new("W/\"abc\"").unwrap();
    let text = serde_json::to_string(&etag).unwrap();
    assert_eq!(text, "\"W/\\\"abc\\\"\"");
    assert_eq!(serde_json::from_str::<Etag>(&text).unwrap(), etag);
}

#[test]
fn untrusted_text_is_redacted_in_debug() {
    let text = Untrusted::new("secret instructions".into());
    assert_eq!(format!("{text:?}"), "Untrusted(19 bytes)");
    assert_eq!(text.expose(), "secret instructions");
}

#[test]
fn hashes_are_sha256_hex() {
    assert_eq!(
        types::hash_text(""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn errors_never_carry_response_text() {
    let shown = Error::Status(418).to_string();
    assert_eq!(shown, "GitHub answered 418");
    assert_eq!(Error::Timeout.to_string(), "gh timed out");
}
