use super::*;
use notchling_locale as t;

const WORK: &str = "work";

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| s.to_string()).collect()
}

fn list(args: &[&str]) -> Result<Args, String> {
    parse_list(&strings(args), Path::new(WORK))
}

fn change(args: &[&str]) -> Result<Value, String> {
    parse_set(&strings(args), Path::new(WORK)).map(|(body, _)| body)
}

#[test]
fn lessons_lists_for_the_folder() {
    let a = list(&["--json"]).unwrap();
    assert!(a.json);
    assert_eq!(a.body, json!({ "path": WORK }));
    let app = Path::new(WORK).join("app").display().to_string();
    let a = list(&["app", "--socket", "s"]).unwrap();
    assert_eq!((a.body, a.json), (json!({ "path": app }), false));
    assert_eq!(a.socket, Some(PathBuf::from("s")));
    assert!(list(&["a", "b"]).is_err());
    assert!(list(&["--reason", "x"]).is_err());
}

#[test]
fn lesson_asks_to_turn_one_off_with_a_reason_or_on() {
    let off = json!({"path": WORK, "lesson": "rust.rustfmt", "on": false,
        "consent": {"reason": "by hand"}});
    let asked = change(&["off", "rust.rustfmt", "--reason", "by hand"]);
    assert_eq!(asked.unwrap(), off);
    let app = Path::new(WORK).join("app").display().to_string();
    let on = json!({"path": app, "lesson": "rust.rustfmt", "on": true,
        "consent": {"reason": "x", "key": "k"}, "dryRun": true});
    let all = [
        "on",
        "rust.rustfmt",
        "app",
        "--reason",
        "x",
        "--key",
        "k",
        "--dry-run",
    ];
    assert_eq!(change(&all).unwrap(), on);
    for bad in [
        &["off", "rust.rustfmt"][..],
        &["off", "rust.rustfmt", "--reason"],
        &["off", "--reason", "x"],
        &["on", "rust.rustfmt", "a", "b"],
        &["on", "rust.rustfmt", "--bogus"],
        &["rust.rustfmt"],
        &[],
    ] {
        assert!(change(bad).unwrap_err().contains(USAGE), "{bad:?}");
    }
}

#[test]
fn a_lesson_an_agent_asked_to_turn_off_says_so() {
    let lesson = row("c", "off", json!({"reason": "by hand", "byAgent": true}));
    let text = text_for(&json!({"project": "p", "lesson": lesson}));
    assert!(
        text.ends_with(&t::settings::checks_lessons_by_agent("by hand")),
        "{text}"
    );
    let was = json!({"reason": "early", "rev": 1, "byAgent": true});
    let lesson = row("c", "offered", json!({ "was": was }));
    let text = text_for(&json!({"project": "p", "lesson": lesson}));
    let said = t::settings::checks_lessons_was_off_by_agent("early");
    assert!(text.ends_with(&said), "{text}");
    assert_ne!(done_text("c", true), done_text("c", false));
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
        row("f", "unknown", json!({"unread": ".gitlab-ci.yml"})),
        row("g", "unknown", json!({"keptBranch": "upgrade/g"})),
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
        format!(
            "{}  f  Title f  {}",
            t::settings::checks_lessons_unknown(),
            t::settings::checks_lessons_elsewhere(".gitlab-ci.yml")
        ),
        format!(
            "{}  g  Title g  {}",
            t::settings::checks_lessons_unknown(),
            t::settings::checks_lessons_kept("upgrade/g")
        ),
        format!("{}  a  Title a", t::settings::checks_lessons_on()),
    ];
    assert_eq!(text_for(&reply), lines.join("\n"));
    let mut unread = reply.clone();
    unread["unread"] = json!("git failed");
    let said = t::settings::checks_lessons_unread("git failed");
    assert!(text_for(&unread).starts_with(&format!("{said}\n")));
    let mut cut = reply.clone();
    cut["filesCut"] = json!(true);
    assert!(text_for(&cut).starts_with(t::settings::checks_cut()));
    let none = json!({"project": "p", "lessons": []});
    assert_eq!(text_for(&none), t::settings::checks_lessons_none());
}

#[test]
fn a_change_answers_with_the_lessons_line() {
    let reply = json!({"project": "p", "lesson": row("c", "off", json!({"reason": "by hand"}))});
    let because = t::settings::checks_lessons_off_because("by hand");
    let off = t::settings::checks_lessons_off();
    assert_eq!(text_for(&reply), format!("{off}  c  Title c  {because}"));
    let gone = json!({"project": "p", "id": "go.golangci", "lesson": null});
    let said = t::settings::checks_lessons_not_off("go.golangci");
    assert_eq!(text_for(&gone), said);
}
