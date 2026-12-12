use serde_json::json;

use super::action_cards::*;
use super::assistant::BotRow;

fn bot() -> BotRow {
    BotRow {
        bot: "assistant".into(),
        organization: "personal".into(),
        ..BotRow::default()
    }
}

fn listed() -> Approvals {
    approvals(&json!({"actions": [
        {"id": "a1", "tool": "gmail.send", "class": "send", "state": "pending",
         "initiator": "owner", "target": "ann@example.com", "chat": "c1", "plan": "Reply.",
         "tainted": true, "private": true, "payloadSha256": "s1",
         "payload": {"kind": "mail", "to": ["ann@example.com"], "cc": ["bo@example.com"],
                     "subject": "Hi", "body": "At 3."}},
        {"id": "a2", "tool": "notion.rows", "class": "send", "state": "draft",
         "initiator": "routine", "why": "timed_out", "target": "notion:tasks",
         "judged": true, "verdict": {"issues": 2}, "payloadSha256": "s2",
         "payload": {"kind": "table", "columns": ["Task", "Due"], "rows": [["Pay", "Mon"]]}},
        {"id": "a3", "tool": "drive.delete", "class": "destroy", "state": "draft",
         "initiator": "agent", "why": "unwatched", "target": "file-1", "summary": {"kind": "text"}},
        {"id": "a4", "tool": "gmail.send", "class": "send", "state": "sent",
         "initiator": "owner", "target": "x@example.com",
         "payload": {"kind": "text", "text": "done"}},
    ], "grants": [{"id": "g1", "tool": "gmail.send", "class": "send",
                   "target": "*@example.com", "until": 5}]}))
}

#[test]
fn a_mail_shows_as_a_mail_and_triage_as_a_table() {
    let a = listed();
    assert_eq!(
        a.cards[0].shown,
        Shown::Mail {
            to: vec!["ann@example.com".into()],
            cc: vec!["bo@example.com".into()],
            subject: "Hi".into(),
            body: "At 3.".into(),
        }
    );
    assert_eq!(
        a.cards[1].shown,
        Shown::Table {
            columns: vec!["Task".into(), "Due".into()],
            rows: vec![vec!["Pay".into(), "Mon".into()]],
        }
    );
    assert_eq!(a.cards[2].shown, Shown::Hidden);
    assert_eq!(a.grants[0].target, "*@example.com");
}

#[test]
fn the_buttons_follow_the_class_the_chat_and_the_payload() {
    let a = listed();
    assert_eq!(
        answers(&a.cards[0]),
        vec![
            Answer::AllowOnce,
            Answer::AllowChat,
            Answer::Always,
            Answer::Edit,
            Answer::Deny
        ]
    );
    assert_eq!(answers(&a.cards[1]), vec![Answer::Deny]);
    assert_eq!(answers(&a.cards[2]), vec![Answer::Deny]);
    assert!(answers(&a.cards[3]).is_empty());
    let mut fresh = a.cards[1].clone();
    fresh.why = String::new();
    assert_eq!(
        answers(&fresh),
        vec![Answer::AllowOnce, Answer::Always, Answer::Deny]
    );
    let mut big = fresh.clone();
    big.shown = Shown::Table {
        columns: vec!["a".into()],
        rows: vec![vec!["x".into()]; MAX_TABLE_ROWS_SHOWN + 1],
    };
    assert_eq!(answers(&big), vec![Answer::Deny]);
    let mut lost = a.cards[0].clone();
    lost.state = "failed".into();
    lost.why = "unknown".into();
    assert_eq!(answers(&lost), vec![Answer::Retry]);
    let mut refused = a.cards[0].clone();
    refused.state = "failed".into();
    refused.why = "no_connector".into();
    assert_eq!(answers(&refused), vec![Answer::Retry]);
}

#[test]
fn a_table_over_the_cap_is_counted_before_anything_is_cut() {
    let rows: Vec<_> = (0..=MAX_TABLE_ROWS_SHOWN)
        .map(|i| json!([i.to_string()]))
        .collect();
    let a = approvals(&json!({"actions": [
        {"id": "t1", "tool": "notion.rows", "class": "send", "state": "pending",
         "initiator": "owner", "target": "notion:tasks", "payloadSha256": "s",
         "payload": {"kind": "table", "columns": ["N"], "rows": rows}}]}));
    match &a.cards[0].shown {
        Shown::Table { rows, .. } => assert_eq!(rows.len(), MAX_TABLE_ROWS_SHOWN + 1),
        other => panic!("{other:?}"),
    }
    assert_eq!(answers(&a.cards[0]), vec![Answer::Deny]);
}

#[test]
fn every_answer_names_the_version_the_owner_read() {
    let a = listed();
    assert_eq!(a.cards[0].sha, "s1");
    let r = decide_request(&bot(), &a.cards[0], Answer::AllowOnce, "");
    assert_eq!(r.args["expectedSha256"], "s1");
}

#[test]
fn always_asks_for_the_domain_for_seven_days() {
    let a = listed();
    let r = decide_request(&bot(), &a.cards[0], Answer::Always, "");
    assert_eq!(r.op, "bots.action.decide");
    assert_eq!(r.args["target"], "*@example.com");
    assert_eq!(r.args["days"], GRANT_DAYS);
    assert_eq!(suggested_pattern("notion:tasks"), "notion:tasks");
    assert_eq!(suggested_pattern("ann@gmail.com"), "ann@gmail.com");
    assert_eq!(suggested_pattern("ann@icloud.com"), "ann@icloud.com");
}

#[test]
fn an_edit_keeps_the_mail_and_changes_only_its_body() {
    let a = listed();
    let r = decide_request(&bot(), &a.cards[0], Answer::Edit, "At 4.");
    assert_eq!(r.args["answer"], "edit");
    assert_eq!(r.args["payload"]["to"][0], "ann@example.com");
    assert_eq!(r.args["payload"]["subject"], "Hi");
    assert_eq!(r.args["payload"]["body"], "At 4.");
    assert!(edited_payload(&a.cards[0].shown, "  ").is_none());
    assert!(edited_payload(&a.cards[1].shown, "x").is_none());
}

#[test]
fn a_routine_draft_says_whether_it_was_judged() {
    let a = listed();
    assert!(judge_line(&a.cards[0]).is_none());
    assert!(judge_line(&a.cards[1]).is_some_and(|l| l.contains('2')));
    let mut b = a.cards[1].clone();
    b.judged = false;
    assert_eq!(
        judge_line(&b).as_deref(),
        Some(notchling_locale::bots::assistant_action_not_judged())
    );
    assert_eq!(meta(&a.cards[0]).len(), 3);
}

#[test]
fn the_list_asks_for_open_actions_and_revoke_names_the_grant() {
    assert_eq!(actions_request(&bot()).args["pending"], true);
    assert_eq!(revoke_request(&bot(), "g1").args["id"], "g1");
}
