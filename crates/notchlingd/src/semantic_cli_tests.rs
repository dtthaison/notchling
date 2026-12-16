use super::*;

fn scanned(list: &[&str]) -> Scanned {
    let raw: Vec<String> = list.iter().map(|s| s.to_string()).collect();
    scan(&raw, USAGE, &[]).unwrap()
}

#[test]
fn a_download_asks_embed_request_with_the_model() {
    let (op, body) = request(&scanned(&[
        "granite-97m-r2@835ad14/p1",
        "--reason",
        "search",
        "--key",
        "k",
    ]))
    .unwrap();
    assert_eq!(op, ops::EMBED_REQUEST);
    assert_eq!(
        body,
        json!({"model": "granite-97m-r2@835ad14/p1", "consent": {"reason": "search", "key": "k"}})
    );
    let (_, dry) = request(&scanned(&["m", "--dry-run"])).unwrap();
    assert_eq!(dry["dryRun"], true);
}

#[test]
fn a_download_needs_exactly_one_model() {
    assert!(request(&scanned(&[])).is_err());
    assert!(request(&scanned(&["a", "b"])).is_err());
}

#[test]
fn the_done_line_names_the_model() {
    assert_eq!(
        done_line(&json!({"result": {"model": "m1"}})),
        "Done: m1 is downloading (the user said yes). It finishes in the background."
    );
}

fn verb(verb: &str, list: &[&str]) -> Result<(&'static str, Value), String> {
    let raw: Vec<String> = list.iter().map(|s| s.to_string()).collect();
    let own: &[&str] = if verb == "set" { &SET_OWN } else { &[] };
    let scanned = scan(&raw, usage_of(verb), own)?;
    request_of(verb, &scanned)
}

#[test]
fn set_sends_only_the_fields_given_with_the_reason() {
    let (op, body) = verb(
        "set",
        &[
            "--search",
            "on",
            "--range",
            "all",
            "--reason",
            "find old work",
        ],
    )
    .unwrap();
    assert_eq!(op, ops::EMBED_REQUEST_SETTINGS);
    assert_eq!(
        body,
        json!({"on": true, "range": "all", "consent": {"reason": "find old work"}})
    );
    let (_, body) = verb("set", &["--paused", "off", "--dry-run"]).unwrap();
    assert_eq!(body["paused"], false);
    assert_eq!(body["dryRun"], true);
    assert!(verb("set", &[]).is_err());
    assert!(verb("set", &["--search", "maybe"]).is_err());
    assert!(verb("set", &["--range", "7d"]).is_err());
    assert!(verb("set", &["on"]).is_err());
}

#[test]
fn remove_cancel_and_refresh_send_their_ops() {
    let (op, body) = verb("remove", &["m1", "--reason", "space", "--key", "k"]).unwrap();
    assert_eq!(op, ops::EMBED_REQUEST_REMOVE);
    assert_eq!(
        body,
        json!({"model": "m1", "consent": {"reason": "space", "key": "k"}})
    );
    let (op, body) = verb("cancel", &["m1"]).unwrap();
    assert_eq!(op, ops::EMBED_REQUEST_CANCEL);
    assert_eq!(body["model"], "m1");
    let (op, _) = verb("refresh", &["--reason", "stale"]).unwrap();
    assert_eq!(op, ops::EMBED_REQUEST_REFRESH);
    assert!(verb("remove", &[]).is_err());
    assert!(verb("cancel", &["a", "b"]).is_err());
    assert!(verb("refresh", &["extra"]).is_err());
}

#[test]
fn the_done_lines_say_what_changed() {
    let free = json!({"free": true, "state": "applied",
        "changes": [{"field": "range", "from": "all", "to": "14d", "wider": false}]});
    assert_eq!(
        done_of("set", &free, true),
        "Done: range all → 14d (no card: it only narrows)."
    );
    let asked = json!({"result": {"changes": [
        {"field": "on", "from": false, "to": true, "wider": true},
        {"field": "paused", "from": true, "to": false, "wider": true}]}});
    assert_eq!(
        done_of("set", &asked, false),
        "Done: Semantic Search off → on, indexing paused → running (the user said yes)."
    );
    assert_eq!(
        done_of("remove", &json!({"result": {"model": "m1"}}), false),
        "Done: m1 is removed from this Mac (the user said yes)."
    );
    assert_eq!(
        done_of("cancel", &json!({"free": true, "model": "m1"}), true),
        "Done: the download of m1 is cancelled."
    );
}

#[test]
fn a_cancel_that_found_nothing_says_so() {
    let reply = json!({"free": true, "state": "applied", "model": "m1", "cancelled": false});
    let line = done_of("cancel", &reply, true);
    assert!(line.contains("nothing was downloading"), "{line}");
    let reply = json!({"free": true, "state": "applied", "model": "m1", "cancelled": true});
    assert_eq!(
        done_of("cancel", &reply, true),
        "Done: the download of m1 is cancelled."
    );
}

#[test]
fn a_refresh_too_soon_says_when_it_can_run_and_no_line_names_a_budget() {
    let reply = json!({"free": true, "state": "waiting", "retryAfterMs": 90_000});
    let line = done_of("refresh", &reply, true);
    assert!(line.starts_with("Not yet"), "{line}");
    assert!(line.contains("2 min"), "{line}");
    let line = done_of("refresh", &json!({"free": true, "state": "applied"}), true);
    assert!(line.contains("this Mac"), "{line}");
    assert!(!line.contains("budget"), "{line}");
}
