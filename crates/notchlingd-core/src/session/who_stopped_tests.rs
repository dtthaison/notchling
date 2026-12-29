use super::*;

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

#[test]
fn a_child_stopped_by_somebody_else_asks_with_a_card_across_every_tool() {
    let tools = [
        ("claude", "claude-kid"),
        ("codex", "codex:kid"),
        ("antigravity", "agy:kid"),
        ("notchling", "notchling:kid"),
    ];
    let stoppers = [
        ("user-app", "at 10#1"),
        ("user-phone", "at 10#2"),
        ("user-cli", "at 10#3"),
        ("other-agent", "at 10#4"),
        ("bot", "at 10#5"),
        ("notchling", "at 10#6"),
        ("unknown-old", "unknown 10"),
    ];
    for (tool, id) in tools {
        for (who, stop_id) in stoppers {
            let r = with_tool(
                &format!("other-{tool}-{who}"),
                tool,
                id,
                TargetState::Stopped,
            );
            r.dir.card_restop.store(tool != "claude", Ordering::SeqCst);
            *r.dir.stop.lock().unwrap() = Some(stop_id.to_string());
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
fn a_child_stopped_by_its_parent_stays_free_where_allowed() {
    let tools = [
        ("claude", "claude-kid", false),
        ("codex", "codex:kid", true),
        ("antigravity", "agy:kid", false),
        ("notchling", "notchling:kid", false),
    ];
    for (tool, id, remove_is_permanent) in tools {
        let r = with_tool(&format!("own-{tool}"), tool, id, TargetState::Running);
        r.dir.card_restop.store(tool != "claude", Ordering::SeqCst);
        let dir = r.dir.clone();
        *r.during.lock().unwrap() = Some(Box::new(move |op| {
            if matches!(op, ops::SESSION_STOP | ops::CODEX_STOP | ops::AGY_CANCEL) {
                *dir.stop.lock().unwrap() = Some("at 10#1".to_string());
            }
            None
        }));
        let halt = r
            .call(ops::SESSION_HALT, json!({"id": id, "how": "stop"}))
            .unwrap();
        assert_eq!(halt["free"], json!(true), "{tool} halt");
        set_state(&r, tool, id, TargetState::Stopped);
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
fn a_crash_between_stop_and_child_note_asks_with_a_card() {
    for (tool, id) in [
        ("codex", "codex:crash"),
        ("antigravity", "agy:crash"),
        ("notchling", "notchling:crash"),
    ] {
        let r = with_tool(&format!("crash-{tool}"), tool, id, TargetState::Stopped);
        r.dir.card_restop.store(true, Ordering::SeqCst);
        *r.dir.stop.lock().unwrap() = Some("at 50#1".to_string());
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
fn running_again_after_a_stop_clears_the_old_stop() {
    for (tool, id) in [
        ("claude", "claude-again"),
        ("codex", "codex:again"),
        ("antigravity", "agy:again"),
        ("notchling", "notchling:again"),
    ] {
        let r = with_tool(&format!("again-{tool}"), tool, id, TargetState::Stopped);
        r.dir.card_restop.store(tool != "claude", Ordering::SeqCst);
        *r.dir.stop.lock().unwrap() = Some("at 20#1".to_string());
        let blocked = r.call(ops::SESSION_DISCARD, json!({"id": id})).unwrap();
        r.card_of(&blocked);
        *r.dir.stop.lock().unwrap() = None;
        set_state(&r, tool, id, TargetState::Running);
        let cont = r.call(ops::SESSION_CONTINUE, continue_args(tool, id));
        if can_continue(tool) {
            assert_eq!(
                cont.unwrap()["free"],
                json!(true),
                "{tool} continue after rerun"
            );
        } else {
            assert_eq!(reason(&cont.unwrap_err()), "not_yet", "{tool}");
        }
        let rm = r.call(ops::SESSION_DISCARD, json!({"id": id})).unwrap_err();
        let expected = if tool == "notchling" {
            "That session is still running."
        } else {
            "Stop that session first."
        };
        assert_eq!(rm.message, expected, "{tool}");
    }
}
