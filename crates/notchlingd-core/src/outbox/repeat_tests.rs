use super::*;

const TOOLS: [&str; 3] = ["job-idle", "codex:t1", "agy:c9"];

fn save(r: &Rig, id: &str, text: &str, from: Option<&str>) -> Result<Value, ApiError> {
    let mut args = json!({"id": id, "text": text});
    if let Some(from) = from {
        args["from"] = json!(from);
    }
    call(r, ops::OUTBOX_EDIT, args)
}

#[test]
fn a_save_made_twice_is_done_the_second_time_for_every_tool() {
    let r = rig();
    for tool in TOOLS {
        let id = id_of(&send(&r, tool, "first"));
        save(&r, &id, "second", Some("first")).unwrap();
        call(&r, ops::OUTBOX_HOLD, json!({"id": id, "on": true})).unwrap();
        let again = save(&r, &id, "second", Some("first"));
        assert_eq!(again.unwrap(), json!({"edited": true}), "{tool}");
        let row = r.store.get(&id).unwrap().unwrap();
        assert_eq!((row.text.as_str(), row.hold_ms), ("second", None), "{tool}");
        assert_eq!(
            code(save(&r, &id, "third", Some("first"))).1,
            "It changed while you edited it.",
            "{tool}"
        );
    }
}

#[test]
fn a_save_the_message_already_has_leaves_a_message_on_its_way_alone() {
    let r = rig();
    for tool in TOOLS {
        let id = id_of(&send(&r, tool, "second"));
        r.store.take(&id, 10).unwrap().unwrap();
        for from in [Some("first"), Some("second"), None] {
            let done = save(&r, &id, "second", from);
            assert_eq!(done.unwrap(), json!({"edited": true}), "{tool} {from:?}");
            let row = r.store.get(&id).unwrap().unwrap();
            assert_eq!(row.state, State::Sending, "{tool} {from:?}");
        }
        r.store
            .set_state(&id, &[State::Sending], State::InQueue, None, None, 11)
            .unwrap();
        for from in [Some("first"), Some("second"), None] {
            let done = save(&r, &id, "second", from);
            assert_eq!(done.unwrap(), json!({"edited": true}), "{tool} {from:?}");
        }
    }
}
