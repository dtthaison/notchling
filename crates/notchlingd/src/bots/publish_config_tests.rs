use super::*;

fn root(content: Option<&str>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("dir");
    if let Some(text) = content {
        std::fs::create_dir_all(dir.path().join(".notchling")).expect("mk");
        std::fs::write(dir.path().join(FILE), text).expect("write");
    }
    dir
}

#[test]
fn the_app_id_comes_from_the_repo_file_for_its_own_repo() {
    let dir = root(Some(
        r#"{"appId":"5986354","repo":"Owner/Name","secret":"x"}"#,
    ));
    assert_eq!(app_id(dir.path(), "owner/name").as_deref(), Some("5986354"));
    assert_eq!(app_id(dir.path(), "other/name"), None);
    let number = root(Some(r#"{"appId":12}"#));
    assert_eq!(app_id(number.path(), "any/thing").as_deref(), Some("12"));
}

#[test]
fn a_missing_odd_or_oversized_file_gives_no_app_id() {
    assert_eq!(app_id(root(None).path(), "o/n"), None);
    for text in [
        r#"{"appId":""}"#,
        r#"{"appId":"12a"}"#,
        r#"{"appId":null}"#,
        "nope",
        "{}",
    ] {
        assert_eq!(app_id(root(Some(text)).path(), "o/n"), None, "{text}");
    }
    let big = format!(r#"{{"appId":"1","pad":"{}"}}"#, "x".repeat(5000));
    assert_eq!(app_id(root(Some(&big)).path(), "o/n"), None);
}
