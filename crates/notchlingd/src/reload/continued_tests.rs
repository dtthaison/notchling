use super::{caller, code, inside, roots, setup_in, Dir, Fake, Setup, PROMPT};
use crate::reload_ops::ReloadOps;
use notchling_local_api::{ops, ClientKind, ErrorCode};
use serde_json::{json, Value};
use std::sync::Arc;

const NEW_ID: &str = "4b5024ef-d1cb-4374-851b-b832ce3c8876";
const RESUMED_ID: &str = "c9a98cb3-af11-4268-9fd5-2ed7912048ad";

fn continued_list() -> Value {
    let mut row =
        crate::acting_ops_tests::row(NEW_ID, json!({"job": "4b5024ef"}), "completed", None);
    row["resumeSessionId"] = json!(RESUMED_ID);
    json!([row])
}

fn continued(tag: &str, fake: &Fake, session: &str) -> (Dir, Setup) {
    let (dir, roots) = roots(tag);
    let s = setup_in(true, PROMPT, continued_list(), roots, None);
    let reload = ReloadOps::inline(Arc::new(fake.clone()));
    reload.set_publish(crate::reload_ops::publisher(s.room.clone()));
    s.ops.attach_reload(reload);
    inside(&s, &dir, session);
    (dir, s)
}

#[test]
fn a_session_continued_under_a_new_id_reloads_itself_by_any_of_its_ids() {
    for asked in ["self", NEW_ID, RESUMED_ID, "4b5024ef"] {
        for session in [RESUMED_ID, NEW_ID] {
            let fake = Fake::default();
            let (_d, s) = continued("continued", &fake, session);
            let done = s
                .ops
                .call(
                    &caller(ClientKind::Cli),
                    ops::SESSION_RELOAD,
                    &json!({"id": asked, "afterTurn": false}),
                )
                .unwrap_or_else(|e| panic!("{asked} as {session}: {e:?}"));
            assert_eq!(done["task"]["phase"], "done", "{asked} as {session}");
            assert_eq!(fake.0.lock().unwrap().restarts, 1, "{asked} as {session}");
        }
    }
}

#[test]
fn an_unrelated_session_may_not_reload_a_continued_one() {
    let fake = Fake::default();
    let (_d, s) = continued(
        "continued-other",
        &fake,
        "7e1d0c52-0000-4000-8000-000000000009",
    );
    for asked in ["self", NEW_ID, RESUMED_ID, "4b5024ef"] {
        let refused = code(s.ops.call(
            &caller(ClientKind::Cli),
            ops::SESSION_RELOAD,
            &json!({"id": asked, "afterTurn": false}),
        ));
        assert_eq!(refused.0, ErrorCode::Forbidden, "{asked}");
    }
    assert_eq!(fake.0.lock().unwrap().restarts, 0);
}
