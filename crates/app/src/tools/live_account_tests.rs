use serde_json::json;

use super::*;
use crate::session_source::{Others, SessionSource};

#[test]
fn parses_session_account_from_row() {
    assert_eq!(
        parse_session_account(&json!({
            "id": "codex:s1",
            "account": {"id": "acct-1111111111111111", "label": "a***@e***.com"}
        })),
        Some(SessionAccount {
            id: "acct-1111111111111111".into(),
            label: "a***@e***.com".into(),
        })
    );
    assert_eq!(parse_session_account(&json!({"id": "codex:s1"})), None);
    assert_eq!(
        parse_session_account(&json!({"id": "codex:s1", "account": {"id": ""}})),
        None
    );
    assert_eq!(
        parse_session_account(&json!({
            "id": "codex:s1",
            "account": {"id": "acct-1111111111111111"}
        })),
        Some(SessionAccount {
            id: "acct-1111111111111111".into(),
            label: "acct-1111111111111111".into(),
        })
    );
}

#[test]
fn others_event_keeps_codex_row_accounts() {
    let others = Others::from_event(&json!({
        "rows": [{
            "id": "codex:s1",
            "name": "fix",
            "project": "api",
            "cwd": "api",
            "group": "completed",
            "label": "Idle",
            "detail": null,
            "sinceMs": 1,
            "target": {"resume": {"session_id": "s1", "cwd": "api"}},
            "suggestedReply": null,
            "transcriptPath": null,
            "host": "Codex",
            "headless": false,
            "configDir": null,
            "command": null,
            "resumeSessionId": null,
            "account": {"id": "acct-2222222222222222", "label": "s***@e***.com"}
        }],
        "delegated": []
    }))
    .expect("others");
    assert_eq!(
        others.accounts.get("codex:s1"),
        Some(&SessionAccount {
            id: "acct-2222222222222222".into(),
            label: "s***@e***.com".into(),
        })
    );
}

#[test]
fn session_changed_sets_and_clears_account_and_set_account_updates_live() {
    let mut live = ToolLive::default();
    let base = json!({
        "id": "codex:s1",
        "name": "fix",
        "project": "api",
        "cwd": "api",
        "group": "completed",
        "label": "Idle",
        "detail": null,
        "sinceMs": 1,
        "target": {"resume": {"session_id": "s1", "cwd": "api"}},
        "suggestedReply": null,
        "transcriptPath": null,
        "host": "Codex",
        "headless": false,
        "configDir": null,
        "command": null,
        "resumeSessionId": null
    });
    let mut with_acct = base.clone();
    with_acct["account"] = json!({"id": "acct-2222222222222222", "label": "s***@e***.com"});
    live.apply(&Event {
        event: topics::SESSION_CHANGED.into(),
        data: json!({"id": "codex:s1", "row": with_acct}),
    });
    assert_eq!(
        live.accounts.get("codex:s1"),
        Some(&Some(SessionAccount {
            id: "acct-2222222222222222".into(),
            label: "s***@e***.com".into(),
        }))
    );

    live.apply(&Event {
        event: topics::SESSION_CHANGED.into(),
        data: json!({"id": "codex:s1", "row": base}),
    });
    assert_eq!(live.accounts.get("codex:s1"), Some(&None));

    live.set_account(
        "codex:s1",
        Some(SessionAccount {
            id: "acct-1111111111111111".into(),
            label: "m***@e***.com".into(),
        }),
        0,
    );
    assert_eq!(
        live.accounts.get("codex:s1"),
        Some(&Some(SessionAccount {
            id: "acct-1111111111111111".into(),
            label: "m***@e***.com".into(),
        }))
    );
}

#[test]
fn a_newer_list_has_the_last_word_over_what_a_move_said() {
    let source = SessionSource::attached();
    source.set_session_account(
        "codex:s1",
        Some(SessionAccount {
            id: "acct-1111111111111111".into(),
            label: "m***@e***.com".into(),
        }),
        0,
    );
    source.seed_event(Event {
        event: topics::SESSIONS_OTHERS.into(),
        data: json!({"rows": [{
            "id": "codex:s1",
            "name": "fix",
            "project": "api",
            "cwd": "api",
            "group": "completed",
            "label": "Idle",
            "detail": null,
            "sinceMs": 1,
            "target": {"resume": {"session_id": "s1", "cwd": "api"}},
            "suggestedReply": null,
            "transcriptPath": null,
            "host": "Codex",
            "headless": false,
            "configDir": null,
            "command": null,
            "resumeSessionId": null
        }], "delegated": []}),
    });
    let view = source.view();
    assert_eq!(view.tools.accounts.get("codex:s1"), None);
    assert!(view.others.unwrap_or_default().accounts.is_empty());
}

fn told(live: &mut ToolLive, name: &str, data: Value) {
    live.apply(&Event {
        event: name.to_owned(),
        data,
    });
}

fn running_with_account() -> ToolLive {
    let mut live = ToolLive::default();
    told(
        &mut live,
        "codex.turn",
        json!({"id": "codex:s1", "state": "started"}),
    );
    let agent = notchling_engine::tools::codex::list::starting("s1", "work/app", 5);
    let mut row = serde_json::to_value(agent).unwrap();
    row["account"] = json!({"id": "acct-1", "label": "a***@e***.com"});
    told(
        &mut live,
        "session.changed",
        json!({"id": "codex:s1", "row": row}),
    );
    live
}

#[test]
fn a_running_session_keeps_its_row_when_the_daemon_has_none_for_a_moment() {
    let mut live = running_with_account();
    told(
        &mut live,
        "session.changed",
        json!({"id": "codex:s1", "row": null}),
    );
    let mut rows = Vec::new();
    live.overlay(&mut rows);
    assert_eq!(rows.len(), 1);
    assert!(live.accounts["codex:s1"].is_some());

    told(
        &mut live,
        "codex.turn",
        json!({"id": "codex:s1", "state": "ended"}),
    );
    told(
        &mut live,
        "session.changed",
        json!({"id": "codex:s1", "row": null}),
    );
    rows.clear();
    live.overlay(&mut rows);
    assert!(rows.is_empty(), "the list decides again");
    assert!(!live.accounts.contains_key("codex:s1"));

    let mut live = running_with_account();
    let gone = json!({"id": "codex:s1", "row": null, "deleted": true});
    told(&mut live, "session.changed", gone);
    live.overlay(&mut rows);
    assert!(rows.is_empty());
}
