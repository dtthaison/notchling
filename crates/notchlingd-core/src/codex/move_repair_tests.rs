use super::*;
use notchling_engine::accounts::codex::store::lane::{DAMAGED_DOC, RECORD_DOC};
use notchling_engine::machines::registry::RegistryFiles;
use notchling_engine::organizations::DOC;
use notchling_engine::store::{doc, put_doc, update_docs, DocChange};
use notchling_engine::tools::codex::turn_lane::{LaneIssue, TurnAccount, TurnLanes};

fn row_of_session(session: &str) -> String {
    format!("codex:{session}")
}

fn lanes(r: &Rig) -> Value {
    r.accounts
        .call(&app(), ops::LANES_LIST, &json!({}))
        .unwrap()
}

fn listed(r: &Rig, session: &str) -> Value {
    lanes(r)["codexSessions"][row_of_session(session)].clone()
}

fn row(r: &Rig, session: &str) -> Value {
    let id = row_of_session(session);
    r.every
        .values((NOW * 1000.0) as i64)
        .into_iter()
        .find(|v| v["id"] == id.as_str())
        .unwrap()
}

fn orgs(r: &Rig) -> Organizations {
    Organizations::new(&r.data_dir).with_home(&r.home)
}

fn put_record(r: &Rig, sessions: Value) {
    let text = json!({"version": 1, "revision": 5, "sessions": sessions});
    put_doc(&r.data_dir, RECORD_DOC, &text.to_string()).unwrap();
}

fn leave_globex_behind(r: &Rig) {
    r.store.switch_to(OTHER_ID).unwrap();
    r.move_codex(SESSION_A, OTHER_ID).unwrap();
    r.store.switch_to(ACTIVE_ID).unwrap();
    r.store.remove(OTHER_ID).unwrap();
}

fn delete_globex(r: &Rig) {
    let machines = RegistryFiles::single(&r.data_dir.join("no-machines"));
    orgs(r).delete(&r.globex, &machines).unwrap();
}

#[test]
fn a_session_of_a_deleted_organization_can_go_back_to_the_active_account() {
    let r = Rig::new("repair-org-deleted", true);
    leave_globex_behind(&r);
    delete_globex(&r);

    assert!(listed(&r, SESSION_A)["account"].is_object());
    assert_eq!(listed(&r, SESSION_A).get("organization"), None);
    let back = r.move_codex(SESSION_A, "active").unwrap();

    assert_eq!(back["followingActive"], true);
    assert_eq!(session_account(&r.data_dir, SESSION_A).unwrap(), None);
}

#[test]
fn a_session_of_a_deleted_organization_belongs_to_the_one_of_its_folder() {
    let r = Rig::new("repair-org-folder", true);
    leave_globex_behind(&r);
    delete_globex(&r);
    orgs(&r)
        .set_folders(&r.acme, &[r.work.display().to_string()])
        .unwrap();

    assert_eq!(listed(&r, SESSION_A)["organization"], r.acme.as_str());
    let moved = r.move_codex(SESSION_A, SPARE_ID).unwrap();

    assert_eq!(moved["account"]["id"], r.slug(SPARE_ID));
}

#[test]
fn an_unreadable_organizations_file_keeps_the_recorded_one_in_the_list() {
    let r = Rig::new("repair-org-closed", true);
    leave_globex_behind(&r);
    put_doc(&r.data_dir, DOC, "not json").unwrap();

    assert_eq!(listed(&r, SESSION_A)["organization"], r.globex.as_str());
}

#[test]
fn a_move_tells_an_agent_that_follows_the_session_no_account() {
    let r = Rig::new("repair-events", true);
    let reply = r.move_codex(SESSION_A, SPARE_ID).unwrap();
    let label = reply["account"]["label"].as_str().unwrap();

    let app_told = r.room.inner.named(topics::SESSION_CHANGED);
    let agents_told = r.room.inner.told_agents(topics::SESSION_CHANGED);

    assert_eq!(
        app_told[0]["row"]["account"], reply["account"],
        "at once after a move"
    );
    assert_eq!(agents_told.len(), app_told.len());
    let text = json!(agents_told).to_string();
    for hidden in [label, r.slug(SPARE_ID).as_str(), "\"account\""] {
        assert!(!text.contains(hidden), "{hidden} in {text}");
    }
    assert_eq!(
        agents_told[0]["row"]["accountRevision"],
        reply["accountRevision"]
    );
    assert_eq!(agents_told[0]["row"]["name"], app_told[0]["row"]["name"]);
}

#[test]
fn a_move_in_the_app_repairs_a_damaged_record_and_keeps_a_copy_of_it() {
    for (tag, account) in [("spare", SPARE_ID), ("active", "active")] {
        let r = Rig::new(&format!("repair-damaged-{tag}"), true);
        put_doc(&r.data_dir, RECORD_DOC, "{broken").unwrap();
        assert!(matches!(
            r.store_lanes.acquire(SESSION_A),
            Err(LaneIssue::Unavailable)
        ));

        let reply = r.move_codex(SESSION_A, account).unwrap();

        assert!(reply["accountRevision"].as_u64().unwrap() > 0, "{tag}");
        assert_eq!(
            session_account(&r.data_dir, SESSION_A).unwrap().is_some(),
            tag == "spare"
        );
        assert_eq!(
            doc(&r.data_dir, DAMAGED_DOC).unwrap().as_deref(),
            Some("{broken")
        );
    }
}

#[test]
fn a_record_of_a_newer_version_is_never_replaced() {
    let r = Rig::new("repair-newer", true);
    let newer = json!({"version": 2, "sessions": []}).to_string();
    put_doc(&r.data_dir, RECORD_DOC, &newer).unwrap();

    let err = r.move_codex(SESSION_A, SPARE_ID).unwrap_err();

    assert_eq!(err.message, chat::codex_move_record_damaged());
    assert_eq!(
        doc(&r.data_dir, RECORD_DOC).unwrap().as_deref(),
        Some(newer.as_str())
    );
}

#[test]
fn one_wrong_entry_makes_only_its_own_session_unavailable() {
    let r = Rig::new("repair-entry", true);
    put_record(
        &r,
        json!([
            {"session": SESSION_A, "account": 5, "organization": r.acme},
            {"session": SESSION_B, "account": SPARE_ID},
        ]),
    );

    assert!(matches!(
        r.store_lanes.acquire(SESSION_A),
        Err(LaneIssue::Unavailable)
    ));
    assert!(matches!(
        r.store_lanes.acquire(SESSION_C),
        Ok(TurnAccount::Default)
    ));
    let shown = json!({"id": "unavailable", "label": chat::codex_menu_unavailable()});
    assert_eq!(row(&r, SESSION_A)["account"], shown);
    assert_eq!(row(&r, SESSION_B)["account"]["id"], r.slug(SPARE_ID));
    assert_eq!(row(&r, SESSION_C).get("account"), None);
    assert_eq!(listed(&r, SESSION_A)["account"], shown);
    assert_eq!(listed(&r, SESSION_A)["organization"], r.acme.as_str());
    assert_eq!(listed(&r, SESSION_B)["account"]["id"], r.slug(SPARE_ID));

    let err = r.move_codex(SESSION_A, OTHER_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_move_other_organization());
    r.move_codex(SESSION_A, "active").unwrap();

    assert_eq!(row(&r, SESSION_A).get("account"), None);
    assert_eq!(
        session_account(&r.data_dir, SESSION_B).unwrap().as_deref(),
        Some(SPARE_ID)
    );
}

#[test]
fn polling_the_accounts_looks_for_a_sessions_folder_once() {
    let r = Rig::new("repair-polls", true);
    let missing = "019a5c3e-e2e0-7bbb-8ccc-000000000999";
    set_session_account(&r.data_dir, SESSION_A, SPARE_ID).unwrap();
    set_session_account(&r.data_dir, missing, SPARE_ID).unwrap();
    r.store.remove(SPARE_ID).unwrap();
    let looks = || r.store_lanes.folder_looks();
    let before = looks();

    r.accounts.publish_changed();
    assert_eq!(looks(), before, "accounts.changed carries no sessions");

    for _ in 0..3 {
        assert_eq!(listed(&r, SESSION_A).get("organization"), None);
    }
    assert_eq!(looks() - before, 2, "one look for each session");

    orgs(&r)
        .set_folders(&r.acme, &[r.work.display().to_string()])
        .unwrap();
    assert_eq!(listed(&r, SESSION_A)["organization"], r.acme.as_str());
    assert_eq!(looks() - before, 2, "a new Organization needs no new look");
}

#[test]
fn a_reply_after_the_record_was_deleted_is_newer_than_every_one_before_it() {
    let r = Rig::new("repair-revision", true);
    let first = r.move_codex(SESSION_A, SPARE_ID).unwrap()["accountRevision"]
        .as_u64()
        .unwrap();
    update_docs(&r.data_dir, &[RECORD_DOC], |_| Ok(vec![DocChange::Remove])).unwrap();

    let back = r.move_codex(SESSION_A, "active").unwrap();

    let second = back["accountRevision"].as_u64().expect("a revision");
    assert!(second > first, "{second} after {first}");
    assert_eq!(row(&r, SESSION_A)["accountRevision"], second);
}
