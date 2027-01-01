use super::*;
use notchling_local_api::ops;
use notchling_locale as t;

const WORK: &str = "work";

fn p(list: bool, args: &[&str]) -> Result<Args, String> {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    parse(list, &args, Path::new(WORK))
}

#[test]
fn lessons_lists_for_the_folder() {
    let a = p(true, &["--json"]).unwrap();
    assert_eq!((a.op, a.json), (ops::CHECKS_LESSONS_LIST, true));
    assert_eq!(a.body, json!({ "path": WORK }));
    let app = Path::new(WORK).join("app").display().to_string();
    let a = p(true, &["app", "--socket", "s"]).unwrap();
    assert_eq!((a.body, a.json), (json!({ "path": app }), false));
    assert_eq!(a.socket, Some(PathBuf::from("s")));
    assert!(p(true, &["a", "b"]).is_err());
    assert!(p(true, &["--reason", "x"]).is_err());
}

#[test]
fn lesson_turns_one_off_with_a_reason_or_on() {
    let a = p(false, &["off", "rust.rustfmt", "--reason", "by hand"]).unwrap();
    assert_eq!(a.op, ops::CHECKS_LESSONS_SET);
    let off = json!({"path": WORK, "lesson": "rust.rustfmt", "on": false, "reason": "by hand"});
    assert_eq!(a.body, off);
    let a = p(false, &["on", "rust.rustfmt", "app"]).unwrap();
    let app = Path::new(WORK).join("app").display().to_string();
    let on = json!({"path": app, "lesson": "rust.rustfmt", "on": true});
    assert_eq!(a.body, on);
    for bad in [
        &["off", "rust.rustfmt"][..],
        &["off", "rust.rustfmt", "--reason"],
        &["on", "rust.rustfmt", "--reason", "x"],
        &["off", "--reason", "x"],
        &["rust.rustfmt"],
        &[],
    ] {
        assert_eq!(p(false, bad), Err(USAGE.to_string()), "{bad:?}");
    }
}

fn row(id: &str, state: &str, more: Value) -> Value {
    let mut row = json!({"id": id, "title": format!("Title {id}"), "state": state});
    for (key, value) in more.as_object().unwrap() {
        row[key] = value.clone();
    }
    row
}

#[test]
fn the_text_puts_off_and_offered_first_and_says_why() {
    let was = json!({"reason": "too early", "rev": 1});
    let reply = json!({"project": "p", "lessons": [
        row("a", "on", json!({})),
        row("b", "offered", json!({"job": "running"})),
        row("c", "off", json!({"reason": "by hand"})),
        row("d", "offered", json!({ "was": was })),
        row("e", "unknown", json!({})),
    ]});
    let lines = [
        format!(
            "{}  c  Title c  {}",
            t::settings::checks_lessons_off(),
            t::settings::checks_lessons_off_because("by hand")
        ),
        format!(
            "{}  b  Title b  {}",
            t::settings::checks_lessons_offered(),
            t::settings::checks_upgrades_running()
        ),
        format!(
            "{}  d  Title d  {}",
            t::settings::checks_lessons_offered(),
            t::settings::checks_lessons_was_off("too early")
        ),
        format!("{}  e  Title e", t::settings::checks_lessons_unknown()),
        format!("{}  a  Title a", t::settings::checks_lessons_on()),
    ];
    assert_eq!(text_for(&reply), lines.join("\n"));
    let mut unread = reply.clone();
    unread["unread"] = json!("git failed");
    let said = t::settings::checks_lessons_unread("git failed");
    assert!(text_for(&unread).starts_with(&format!("{said}\n")));
    let none = json!({"project": "p", "lessons": []});
    assert_eq!(text_for(&none), t::settings::checks_lessons_none());
}

#[test]
fn a_change_answers_with_the_lessons_line() {
    let reply = json!({"project": "p", "lesson": row("c", "off", json!({"reason": "by hand"}))});
    let because = t::settings::checks_lessons_off_because("by hand");
    let off = t::settings::checks_lessons_off();
    assert_eq!(text_for(&reply), format!("{off}  c  Title c  {because}"));
}
