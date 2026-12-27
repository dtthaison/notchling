use crate::chat_cli::*;
use serde_json::json;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_string()).collect()
}

#[cfg(unix)]
#[test]
fn open_file_takes_a_path_and_an_optional_session() {
    let args = parse(&words(&[
        "open-file",
        "/tmp/a.rb",
        "--session",
        "s1",
        "--json",
    ]))
    .unwrap();
    assert_eq!(args.path, "/tmp/a.rb");
    assert_eq!(args.session.as_deref(), Some("s1"));
    assert!(args.json);
}

#[test]
fn a_relative_path_becomes_absolute() {
    let args = parse(&words(&["open-file", "a.rb"])).unwrap();
    assert!(std::path::Path::new(&args.path).is_absolute());
    assert!(args.path.ends_with("a.rb"));
}

#[test]
fn a_missing_path_or_an_unknown_option_is_usage() {
    assert!(parse(&words(&["open-file"])).is_err());
    assert!(parse(&words(&["open-file", "/a", "--bogus"])).is_err());
    assert!(parse(&words(&["open-file", "/a", "--session"])).is_err());
    assert!(parse(&words(&["close"])).is_err());
}

#[test]
fn the_sentence_names_the_file() {
    assert_eq!(
        sentence(&json!({"ok": true, "path": "/tmp/a.rb"})),
        "Opened /tmp/a.rb in Chat."
    );
}

#[test]
fn a_file_no_app_is_there_to_show_is_a_failure() {
    let reply = json!({"ok": true, "path": "a.rb", "shown": false});
    for asked_json in [true, false] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = finish(&reply, asked_json, &mut out, &mut err);
        assert_eq!(code, crate::contract::NOT_RUNNING);
        let said = String::from_utf8([out, err].concat()).unwrap();
        assert!(said.contains("Notchling isn't running"), "{said}");
    }
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let shown = json!({"ok": true, "path": "a.rb"});
    assert_eq!(
        finish(&shown, false, &mut out, &mut err),
        crate::contract::OK
    );
}
