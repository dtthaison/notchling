use super::*;
use notchling_engine::accounts::codex::store::lane::RECORD_DOC;
use notchling_engine::organizations::DOC;
use notchling_engine::store::{doc, put_doc};

fn row_of_session(session: &str) -> String {
    format!("codex:{session}")
}

fn lanes(r: &Rig) -> Value {
    r.accounts
        .call(&app(), ops::LANES_LIST, &json!({}))
        .unwrap()
}

fn listed_row(r: &Rig, session: &str) -> Value {
    let id = row_of_session(session);
    r.every
        .values((NOW * 1000.0) as i64)
        .into_iter()
        .find(|v| v["id"] == id.as_str())
        .unwrap()
}

fn recorded(r: &Rig) -> Value {
    serde_json::from_str(&doc(&r.data_dir, RECORD_DOC).unwrap().unwrap()).unwrap()
}

fn told_row(r: &Rig) -> Value {
    r.room.inner.named(topics::SESSION_CHANGED).last().unwrap()["row"].clone()
}

#[test]
fn lanes_list_sends_every_recorded_session_with_its_account_and_organization() {
    let r = Rig::new("review-sessions", true);
    r.move_codex(SESSION_A, SPARE_ID).unwrap();

    let reply = lanes(&r);

    let entry = &reply["codexSessions"][row_of_session(SESSION_A)];
    assert_eq!(entry["account"]["id"], r.slug(SPARE_ID));
    assert!(entry["account"]["label"].as_str().unwrap().contains('*'));
    assert_eq!(entry["organization"], r.acme.as_str());
    let sessions = reply["codexSessions"].as_object().unwrap();
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    assert!(!reply["codexSessions"].to_string().contains(SPARE_ID));
    r.assert_no_raw_emails(&reply.to_string(), "lanes.list");
}

#[test]
fn a_move_writes_the_organization_and_a_removed_account_cannot_leave_it() {
    let r = Rig::new("review-org", true);
    r.store.switch_to(OTHER_ID).unwrap();
    r.move_codex(SESSION_A, OTHER_ID).unwrap();
    assert_eq!(
        recorded(&r)["sessions"][0]["organization"],
        r.globex.as_str()
    );
    r.store.switch_to(ACTIVE_ID).unwrap();
    r.store.remove(OTHER_ID).unwrap();

    for target in ["active", SPARE_ID] {
        let err = r.move_codex(SESSION_A, target).unwrap_err();
        assert_eq!(
            err.message,
            chat::codex_move_other_organization(),
            "{target}"
        );
    }

    assert_eq!(
        session_account(&r.data_dir, SESSION_A).unwrap().as_deref(),
        Some(OTHER_ID)
    );
    let entry = &lanes(&r)["codexSessions"][row_of_session(SESSION_A)];
    assert_eq!(entry["organization"], r.globex.as_str());
}

#[test]
fn an_unreadable_organizations_file_does_not_forget_the_recorded_organization() {
    let r = Rig::new("review-closed", true);
    r.move_codex(SESSION_A, SPARE_ID).unwrap();
    r.store.remove(SPARE_ID).unwrap();
    put_doc(&r.data_dir, DOC, "not json").unwrap();

    let err = r.move_codex(SESSION_A, "active").unwrap_err();

    assert_eq!(err.message, chat::codex_move_unknown_organization());
    assert_eq!(
        session_account(&r.data_dir, SESSION_A).unwrap().as_deref(),
        Some(SPARE_ID)
    );
}

#[test]
fn every_account_sent_carries_the_records_revision_and_each_write_raises_it() {
    let r = Rig::new("review-revision", true);

    let reply = r.move_codex(SESSION_A, SPARE_ID).unwrap();
    let first = reply["accountRevision"].as_u64().expect("reply revision");
    assert_eq!(listed_row(&r, SESSION_A)["accountRevision"], first);
    assert_eq!(listed_row(&r, SESSION_B)["accountRevision"], first);
    assert_eq!(told_row(&r)["accountRevision"], first);

    let back = r.move_codex(SESSION_A, "active").unwrap();
    let second = back["accountRevision"].as_u64().expect("reply revision");
    assert!(second > first, "{second} after {first}");
    let row = listed_row(&r, SESSION_A);
    assert!(row.get("account").is_none(), "{row}");
    assert_eq!(row["accountRevision"], second);
    assert_eq!(told_row(&r)["accountRevision"], second);
}

#[test]
fn an_account_removed_before_the_locks_answers_unknown_account() {
    let r = Rig::new("review-removed-late", true);
    let store = r.store.clone();
    r.codex
        .set_on_resolved(Arc::new(move || store.remove(SPARE_ID).unwrap()));

    let err = r.move_codex(SESSION_A, SPARE_ID).unwrap_err();

    assert_eq!(err.message, chat::codex_move_unknown_account());
    assert_eq!(session_account(&r.data_dir, SESSION_A).unwrap(), None);
}
