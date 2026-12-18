use super::*;

fn card(reason: Option<&str>) -> Card {
    Card {
        key: "agent-card-1-0".into(),
        tool: "Bash".into(),
        summary: "git push origin main".into(),
        folder: "/work/project".into(),
        reason: reason.map(str::to_string),
        limit: Duration::from_secs(600),
    }
}

#[test]
fn the_question_names_the_tool_the_call_the_folder_and_the_reason() {
    let text = question(&card(Some("Pushing changes others can see.")));
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[0].contains("Bash"), "{text}");
    assert_eq!(lines[1], "git push origin main");
    assert!(lines[2].contains("/work/project"), "{text}");
    assert!(
        lines[3].contains("Pushing changes others can see."),
        "{text}"
    );
    assert_eq!(question(&card(None)).lines().count(), 3);
}

#[test]
fn the_card_offers_allow_and_deny_and_ends_at_the_deadline() {
    let args = open_args(&card(None), 1_000);
    assert_eq!(args["choices"], json!(choices()));
    assert_eq!(choices().len(), 2);
    assert_eq!(args["key"], "agent-card-1-0");
    assert_eq!(args["wait"], true);
    assert_eq!(args["deadlineMs"], 601_000);
    assert!(args.get("mainMayAnswer").is_none());
}

#[test]
fn only_the_allow_answer_allows() {
    let allow = allow_word();
    let deny = choices()[1].clone();
    let answered = |answer: &str| json!({"state": "answered", "answer": answer});
    assert_eq!(reply_of(&answered(&allow), &allow), Some(Reply::Allow));
    assert_eq!(reply_of(&answered(&deny), &allow), Some(Reply::Deny));
    assert_eq!(reply_of(&answered("sure, go"), &allow), Some(Reply::Deny));
    assert_eq!(reply_of(&json!({"state": "open"}), &allow), None);
    assert_eq!(reply_of(&json!({}), &allow), None);
    assert_eq!(
        reply_of(&json!({"state": "expired"}), &allow),
        Some(Reply::Timeout)
    );
    assert_eq!(
        reply_of(&json!({"state": "dismissed"}), &allow),
        Some(Reply::Deny)
    );
    assert_eq!(
        reply_of(&json!({"state": "withdrawn"}), &allow),
        Some(Reply::Deny)
    );
}

#[test]
fn no_daemon_means_no_card() {
    let dir = std::env::temp_dir().join(format!("nl-card-{}", std::process::id()));
    let cards = DaemonCards {
        socket: Some(dir.join("missing.sock")),
    };
    assert!(cards.open(&card(None)).is_err());
    let cancel = AtomicBool::new(false);
    assert!(cards.wait("q-1", Duration::from_secs(5), &cancel).is_err());
}
