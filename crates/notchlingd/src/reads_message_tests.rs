use super::*;

fn user(n: usize, text: &str) -> String {
    json!({"type": "user", "uuid": format!("u{n}"), "timestamp": "2026-11-08T08:00:01.000Z",
        "message": {"role": "user", "content": text}})
    .to_string()
}

fn assistant(n: usize, text: &str) -> String {
    json!({"type": "assistant", "uuid": format!("a{n}"), "timestamp": "2026-11-08T08:00:05.000Z",
        "message": {"id": format!("m{n}"), "role": "assistant",
            "content": [{"type": "text", "text": text}]}})
    .to_string()
}

fn plant(rig: &Rig, name: &str, lines: &[String]) -> String {
    let dir = rig.home.join("transcripts");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.jsonl"));
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    path.display().to_string()
}

fn rigged(tag: &str) -> Rig {
    let rig = rig(tag);
    let mine = plant(
        &rig,
        "mine",
        &[
            user(1, "Write the notes"),
            assistant(2, "# Notes\n\n- one **bold**\n- two"),
            user(3, "Mail c.doe@work-corp.com"),
            assistant(4, "Sent to c.doe@work-corp.com"),
        ],
    );
    let theirs = plant(
        &rig,
        "theirs",
        &[user(1, "FAR-SECRET"), assistant(2, "FAR-ANSWER")],
    );
    let (work, other) = (
        format!("{}/x", rig.work_dir),
        format!("{}/y", rig.other_dir),
    );
    *rig.ops.sessions.lock().unwrap() = json!([
        {"id": "s1", "cwd": work, "transcriptPath": mine},
        {"id": "s3", "cwd": work, "transcriptPath": mine, "resumeSessionId": "sess-3"},
        {"id": "s4", "cwd": work},
        {"id": "s2", "cwd": other, "transcriptPath": theirs},
    ]);
    rig
}

fn ask(rig: &Rig, args: Value) -> Result<Value, ApiError> {
    rig.ops.call(&caller(), ops::SESSIONS_MESSAGE, &args)
}

#[cfg(unix)]
#[test]
fn a_message_comes_back_as_markdown_or_as_html_from_the_same_renderer() {
    let rig = rigged("msg-formats");
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let md = ask(&rig, json!({"id": "s1", "message": "2"})).unwrap();
    assert_eq!(md["format"], json!("markdown"));
    assert_eq!(md["text"], json!("# Notes\n\n- one **bold**\n- two"));
    assert_eq!(md["message"]["role"], json!("assistant"));
    assert_eq!(md["message"]["number"], json!(2));
    let html = ask(&rig, json!({"id": "s1", "message": "2", "format": "html"})).unwrap();
    assert_eq!(html["format"], json!("html"));
    assert_eq!(
        html["text"],
        json!(notchling_engine::markdown::html::to_html(
            "# Notes\n\n- one **bold**\n- two"
        ))
    );
    assert!(html["text"]
        .as_str()
        .unwrap()
        .contains("<strong>bold</strong>"));
}

#[cfg(unix)]
#[test]
fn a_message_is_named_by_its_id_its_number_or_last() {
    let rig = rigged("msg-names");
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let last = ask(&rig, json!({"id": "s1", "message": "last"})).unwrap();
    assert_eq!(last["message"]["number"], json!(4));
    let last_user = ask(&rig, json!({"id": "s1", "message": "last-user"})).unwrap();
    assert_eq!(last_user["message"]["number"], json!(3));
    let id = last["message"]["id"].as_str().unwrap().to_string();
    let by_id = ask(&rig, json!({"id": "s1", "message": id})).unwrap();
    assert_eq!(by_id["message"]["number"], json!(4));
    let first = ask(&rig, json!({"id": "s1", "message": "1"})).unwrap();
    assert_eq!(first["message"]["role"], json!("user"));
    assert_eq!(first["text"], json!("Write the notes"));
}

#[cfg(unix)]
#[test]
fn another_session_is_masked_and_the_callers_own_is_not() {
    let rig = rigged("msg-mask");
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let own = ask(&rig, json!({"id": "s1", "message": "4"})).unwrap();
    assert_eq!(own["text"], json!("Sent to c.doe@work-corp.com"));
    assert_eq!(own["masked"], json!(false));
    let mate = ask(&rig, json!({"id": "s3", "message": "4"})).unwrap();
    assert_eq!(mate["text"], json!("Sent to c***@w***.com"));
    assert_eq!(mate["masked"], json!(true));
}

#[cfg(unix)]
#[test]
fn a_session_of_another_organization_is_the_same_error_as_a_missing_one() {
    let rig = rigged("msg-other-org");
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let far = ask(&rig, json!({"id": "s2", "message": "last"})).unwrap_err();
    let none = ask(&rig, json!({"id": "nope", "message": "last"})).unwrap_err();
    assert_eq!(far.message, none.message);
    assert_eq!(far.data, none.data);
    assert!(!format!("{far:?}").contains("FAR-"));
}

#[cfg(unix)]
#[test]
fn bad_arguments_and_unreadable_sessions_say_why() {
    let rig = rigged("msg-bad");
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    for args in [
        json!({}),
        json!({"id": "s1"}),
        json!({"message": "1"}),
        json!({"id": "s1", "message": "1", "format": "pdf"}),
        json!({"id": "s1", "message": 1}),
    ] {
        let error = ask(&rig, args).unwrap_err();
        assert_eq!(error.data.unwrap()["reason"], json!("usage"));
    }
    let no_transcript = ask(&rig, json!({"id": "s4", "message": "1"})).unwrap_err();
    assert_eq!(
        no_transcript.data.unwrap()["reason"],
        json!("no_transcript")
    );
    for wanted in ["99", "zzz", "0"] {
        let error = ask(&rig, json!({"id": "s1", "message": wanted})).unwrap_err();
        assert_eq!(error.data.unwrap()["reason"], json!("no_message"));
    }
}

#[cfg(unix)]
#[test]
fn without_a_verified_session_nothing_is_read() {
    let rig = rigged("msg-none");
    for identity in [None, Some(who(false, "s1", Some(&rig.work)))] {
        let _bound = bind_identity(identity);
        let reply = ask(&rig, json!({"id": "s1", "message": "1"})).unwrap();
        assert_eq!(reply["reason"], json!("no_session"));
        assert!(reply.get("text").is_none());
    }
}
