use super::*;
use crate::control_stops::{current_stopper, StopBy};

fn row(tool: &'static str, id: &str, state: TargetState) -> Target {
    Target {
        id: id.to_string(),
        tool,
        folder: "work/a".to_string(),
        name: format!("{tool} child"),
        remote: false,
        state,
        also: Vec::new(),
    }
}

fn with_tool(tag: &str, tool: &'static str, id: &str, state: TargetState) -> Rig {
    let r = rig(tag);
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert(id.to_string(), row(tool, id, state));
    r.dir.trusted.lock().unwrap().insert("work/a".to_string());
    r.dir
        .orgs
        .lock()
        .unwrap()
        .insert("work/a".to_string(), "Personal".to_string());
    r.make_child(id, "parent");
    r
}

fn set_state(r: &Rig, tool: &'static str, id: &str, state: TargetState) {
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert(id.to_string(), row(tool, id, state));
}

fn continue_args(tool: &str, id: &str) -> Value {
    if tool == "claude" {
        json!({"id": id, "account": "work"})
    } else {
        json!({"id": id, "tool": "claude"})
    }
}

fn can_continue(tool: &str) -> bool {
    matches!(tool, "claude" | "codex")
}

fn wire_stop_hook(r: &Rig, target_id: String, claude_stop_id: &'static str) {
    let dir = r.dir.clone();
    *r.during.lock().unwrap() = Some(Box::new(move |op| {
        if matches!(op, ops::SESSION_STOP | ops::CODEX_STOP | ops::AGY_CANCEL) {
            let by = current_stopper(None);
            if target_id.starts_with("claude-") {
                *dir.stop.lock().unwrap() = Some(claude_stop_id.to_string());
            } else {
                let prev = dir.store.stop_record(&target_id).ok().flatten();
                let keep =
                    matches!(by, StopBy::Agent { .. }) && prev.as_ref().is_some_and(|p| p.by != by);
                if !keep {
                    let _ = dir.store.record_stop(&target_id, 10, by);
                }
            }
        }
        None
    }));
}

#[test]
fn a_child_stopped_by_somebody_else_asks_with_a_card_across_every_tool() {
    let tools = [
        ("claude", "claude-kid"),
        ("codex", "codex:kid"),
        ("antigravity", "agy:kid"),
        ("notchling", "notchling:kid"),
    ];
    let stoppers = [
        (
            "user-app",
            StopBy::User {
                via: Some("app".into()),
            },
        ),
        (
            "user-phone",
            StopBy::User {
                via: Some("phone".into()),
            },
        ),
        (
            "user-cli",
            StopBy::User {
                via: Some("cli".into()),
            },
        ),
        (
            "other-agent",
            StopBy::Agent {
                session: Some("other".into()),
            },
        ),
        ("bot", StopBy::Bot { name: None }),
        (
            "notchling",
            StopBy::Notchling {
                why: Some("move".into()),
            },
        ),
        ("unknown-old", StopBy::Unknown),
    ];
    for (tool, id) in tools {
        for (who, by) in &stoppers {
            let r = with_tool(
                &format!("other-{tool}-{who}"),
                tool,
                id,
                TargetState::Stopped,
            );
            if tool == "claude" {
                *r.dir.stop.lock().unwrap() = Some("at 10".to_string());
            } else {
                r.dir.store.record_stop(id, 10, by.clone()).unwrap();
            }
            let halt = r
                .call(ops::SESSION_HALT, json!({"id": id, "how": "stop"}))
                .unwrap();
            if tool == "claude" {
                assert_eq!(halt["free"], json!(true), "{tool} {who} halt");
            } else {
                r.card_of(&halt);
                assert!(r.ops_run().is_empty(), "{tool} {who} halt ran before card");
            }
            let discard = r.call(ops::SESSION_DISCARD, json!({"id": id})).unwrap();
            r.card_of(&discard);
            let cont = r.call(ops::SESSION_CONTINUE, continue_args(tool, id));
            if can_continue(tool) {
                r.card_of(&cont.unwrap());
            } else {
                assert_eq!(reason(&cont.unwrap_err()), "not_yet", "{tool} {who}");
            }
        }
    }
}

#[test]
fn parent_stopping_a_working_child_stays_free_when_its_turn_ends() {
    let tools = [
        ("codex", "codex:kid", true),
        ("antigravity", "agy:kid", false),
        ("notchling", "notchling:kid", false),
    ];
    for (tool, id, remove_is_permanent) in tools {
        let r = with_tool(&format!("work-{tool}"), tool, id, TargetState::Running);
        r.dir.busy.lock().unwrap().insert(id.to_string());
        wire_stop_hook(&r, id.to_string(), "at 10");
        let halt = r
            .call(ops::SESSION_HALT, json!({"id": id, "how": "stop"}))
            .unwrap();
        assert_eq!(halt["free"], json!(true), "{tool} halt");
        let saved = r.dir.store.stop_record(id).unwrap().unwrap();
        assert_eq!(
            saved.by,
            StopBy::Agent {
                session: Some("parent".into())
            },
            "{tool}"
        );
        r.dir.busy.lock().unwrap().remove(id);
        set_state(&r, tool, id, TargetState::Stopped);
        let restop = r
            .call(ops::SESSION_HALT, json!({"id": id, "how": "stop"}))
            .unwrap();
        assert_eq!(restop["free"], json!(true), "{tool} restop after turn end");
        let cont = r.call(ops::SESSION_CONTINUE, continue_args(tool, id));
        if can_continue(tool) {
            assert_eq!(cont.unwrap()["free"], json!(true), "{tool} continue");
        } else {
            assert_eq!(reason(&cont.unwrap_err()), "not_yet", "{tool} continue");
        }
        let discard = r.call(ops::SESSION_DISCARD, json!({"id": id})).unwrap();
        if remove_is_permanent {
            r.card_of(&discard);
        } else {
            assert_eq!(discard["free"], json!(true), "{tool} remove");
        }
    }
}

#[test]
fn parent_interrupt_is_recorded_as_parent_and_keeps_child_free() {
    for (tool, id) in [("codex", "codex:int"), ("antigravity", "agy:int")] {
        let r = with_tool(&format!("int-{tool}"), tool, id, TargetState::Running);
        wire_stop_hook(&r, id.to_string(), "at 10");
        let intr = r
            .call(ops::SESSION_HALT, json!({"id": id, "how": "interrupt"}))
            .unwrap();
        assert_eq!(intr["free"], json!(true), "{tool} interrupt");
        let saved = r.dir.store.stop_record(id).unwrap().unwrap();
        assert_eq!(
            saved.by,
            StopBy::Agent {
                session: Some("parent".into())
            },
            "{tool}"
        );
        set_state(&r, tool, id, TargetState::Stopped);
        let halt = r
            .call(ops::SESSION_HALT, json!({"id": id, "how": "stop"}))
            .unwrap();
        assert_eq!(halt["free"], json!(true), "{tool} stop after own interrupt");
    }
}

#[test]
fn agent_say_is_free_for_child_and_never_clears_a_users_stop() {
    for (tool, id) in [
        ("codex", "codex:say"),
        ("antigravity", "agy:say"),
        ("notchling", "notchling:say"),
    ] {
        let r = with_tool(&format!("say-{tool}"), tool, id, TargetState::Stopped);
        let user_stop = r
            .dir
            .store
            .record_stop(
                id,
                50,
                StopBy::User {
                    via: Some("app".into()),
                },
            )
            .unwrap();
        let dir = r.dir.clone();
        let target = id.to_string();
        *r.during.lock().unwrap() = Some(Box::new(move |op| {
            if matches!(op, ops::SESSION_SEND | ops::CODEX_SEND | ops::AGY_SEND) {
                let by = current_stopper(None);
                let agent = match &by {
                    StopBy::User { .. } => None,
                    StopBy::Agent {
                        session: Some(session),
                    } => Some(session.clone()),
                    _ => return None,
                };
                let before = dir.store.stop_record(&target).ok().flatten().map(|s| s.seq);
                let _ = dir.store.clear_stop_if(&target, before, agent.as_deref());
            }
            None
        }));
        let said = r
            .call(ops::SESSION_SAY, json!({"id": id, "text": TEXT}))
            .unwrap();
        assert_eq!(said["free"], json!(true), "{tool} say stays free");
        assert_eq!(
            r.dir.store.stop_record(id).unwrap(),
            Some(user_stop.clone()),
            "{tool} agent say must keep user stop"
        );
        let halt = r
            .call(ops::SESSION_HALT, json!({"id": id, "how": "stop"}))
            .unwrap();
        r.card_of(&halt);
    }
}

#[test]
fn unreadable_stop_record_asks_with_a_card() {
    for (tool, id) in [
        ("codex", "codex:err"),
        ("antigravity", "agy:err"),
        ("notchling", "notchling:err"),
    ] {
        let r = with_tool(&format!("err-{tool}"), tool, id, TargetState::Stopped);
        r.dir.stop_read_err.store(true, Ordering::SeqCst);
        let halt = r
            .call(ops::SESSION_HALT, json!({"id": id, "how": "stop"}))
            .unwrap();
        r.card_of(&halt);
        let discard = r.call(ops::SESSION_DISCARD, json!({"id": id})).unwrap();
        r.card_of(&discard);
        let cont = r.call(ops::SESSION_CONTINUE, continue_args(tool, id));
        if can_continue(tool) {
            r.card_of(&cont.unwrap());
        } else {
            assert_eq!(reason(&cont.unwrap_err()), "not_yet", "{tool}");
        }
    }
}

#[test]
fn no_record_and_stopped_asks_while_no_record_and_running_is_free() {
    for (tool, id) in [
        ("codex", "codex:norec"),
        ("antigravity", "agy:norec"),
        ("notchling", "notchling:norec"),
    ] {
        let stopped = with_tool(&format!("norec-s-{tool}"), tool, id, TargetState::Stopped);
        let halt = stopped
            .call(ops::SESSION_HALT, json!({"id": id, "how": "stop"}))
            .unwrap();
        stopped.card_of(&halt);
        let running = with_tool(&format!("norec-r-{tool}"), tool, id, TargetState::Running);
        let halt = running
            .call(ops::SESSION_HALT, json!({"id": id, "how": "stop"}))
            .unwrap();
        assert_eq!(halt["free"], json!(true), "{tool}");
        let rm = running
            .call(ops::SESSION_DISCARD, json!({"id": id}))
            .unwrap_err();
        let expected = if tool == "notchling" {
            "That session is still running."
        } else {
            "Stop that session first."
        };
        assert_eq!(rm.message, expected, "{tool}");
    }
}

#[test]
fn a_crash_between_stop_and_child_note_asks_with_a_card() {
    for (tool, id) in [
        ("codex", "codex:crash"),
        ("antigravity", "agy:crash"),
        ("notchling", "notchling:crash"),
    ] {
        let r = with_tool(&format!("crash-{tool}"), tool, id, TargetState::Stopped);
        r.dir
            .store
            .record_stop(
                id,
                50,
                StopBy::User {
                    via: Some("app".into()),
                },
            )
            .unwrap();
        for reply in [
            r.call(ops::SESSION_HALT, json!({"id": id, "how": "stop"}))
                .unwrap(),
            r.call(ops::SESSION_DISCARD, json!({"id": id})).unwrap(),
        ] {
            r.card_of(&reply);
        }
        let cont = r.call(ops::SESSION_CONTINUE, continue_args(tool, id));
        if can_continue(tool) {
            r.card_of(&cont.unwrap());
        } else {
            assert_eq!(reason(&cont.unwrap_err()), "not_yet", "{tool}");
        }
    }
}

#[test]
fn approved_compact_keeps_user_stop_and_approved_message_clears_it() {
    let r = rig("compact-card");
    r.dir.sessions.lock().unwrap().insert(
        "notchling:kid".to_string(),
        row("notchling", "notchling:kid", TargetState::Stopped),
    );
    r.dir.trusted.lock().unwrap().insert("work/a".to_string());
    r.dir
        .orgs
        .lock()
        .unwrap()
        .insert("work/a".to_string(), "Personal".to_string());
    let user_stop = r
        .dir
        .store
        .record_stop(
            "notchling:kid",
            50,
            StopBy::User {
                via: Some("app".into()),
            },
        )
        .unwrap();
    let dir = r.dir.clone();
    *r.during.lock().unwrap() = Some(Box::new(move |op| {
        if matches!(op, ops::SESSION_COMMAND | ops::SESSION_SEND) {
            let by = current_stopper(None);
            if matches!(by, StopBy::User { .. }) {
                let before = dir
                    .store
                    .stop_record("notchling:kid")
                    .ok()
                    .flatten()
                    .map(|s| s.seq);
                let _ = dir.store.clear_stop_if("notchling:kid", before, None);
            }
        }
        None
    }));
    let compact = r
        .call(
            ops::SESSION_RUN,
            json!({"id": "notchling:kid", "command": "/compact"}),
        )
        .unwrap();
    let compact_card = r.card_of(&compact);
    assert_eq!(r.allow(&compact_card, "mac").state.as_str(), "applied");
    assert_eq!(
        r.dir.store.stop_record("notchling:kid").unwrap(),
        Some(user_stop),
        "approved /compact must not clear user stop"
    );
    let say = r
        .call(
            ops::SESSION_SAY,
            json!({"id": "notchling:kid", "text": TEXT}),
        )
        .unwrap();
    let say_card = r.card_of(&say);
    assert_eq!(r.allow(&say_card, "mac").state.as_str(), "applied");
    assert_eq!(
        r.dir.store.stop_record("notchling:kid").unwrap(),
        None,
        "approved message must clear user stop"
    );
}
