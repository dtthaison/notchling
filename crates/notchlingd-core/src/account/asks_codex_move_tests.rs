use super::rig::*;
use super::*;
use crate::consent_testkit::{agent_caller, app_caller};
use notchling_engine::providers::ProviderAccount;
use notchling_engine::sessions::AgentTarget;
use notchling_locale::chat;

const CODEX_SESSION: &str = "codex:019a5c3e-e2e0-7bbb-8ccc-000000000201";
const CODEX_RAW: &str = "019a5c3e-e2e0-7bbb-8ccc-000000000201";

fn codex_agent(id: &str, name: &str, cwd: &str) -> Agent {
    Agent {
        id: id.to_string(),
        name: name.to_string(),
        project: "notchling".to_string(),
        cwd: cwd.to_string(),
        group: notchling_engine::sessions::AgentGroup::Completed,
        label: "Idle".to_string(),
        detail: None,
        since_ms: 0,
        target: AgentTarget::Resume {
            session_id: CODEX_RAW.to_string(),
            cwd: cwd.to_string(),
        },
        suggested_reply: None,
        transcript_path: None,
        host: "Codex".to_string(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

fn setup(tag: &str) -> Rig {
    let r = rig(tag);
    r.book.with(|w| {
        w.codex_sessions = vec![codex_agent(CODEX_SESSION, "Fix auth bug", HERE)];
        w.codex_supported = true;
    });
    r
}

fn reason(err: &ApiError) -> &str {
    err.data
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default()
}

#[test]
fn codex_move_opens_card_with_masked_fields_and_yes_runs_translated_op() {
    let r = setup("codex-move-yes");
    let to = r.codex(C2);
    let opened = r
        .asks
        .call(
            &agent_caller(),
            ops::ACCOUNTS_REQUEST,
            &json!({
                "action": "move",
                "args": {"session": CODEX_SESSION, "to": to},
                "consent": {"reason": "need more headroom"}
            }),
        )
        .unwrap();
    assert_eq!(opened["state"], "waiting");
    let text = opened.to_string();
    for raw in ["dan@work.com", "eve@work.com", C1, C2] {
        assert!(!text.contains(raw), "{raw} leaked in {text}");
    }
    let facts = opened["request"]["facts"].as_array().unwrap();
    let line = facts
        .iter()
        .find(|f| f["line"] == "consent-account-move-codex")
        .expect("codex move fact");
    assert_eq!(line["args"]["name"], "Fix auth bug");
    assert_eq!(opened["request"]["reason"], "need more headroom");

    let id = opened["request"]["id"].as_str().unwrap().to_string();
    let ran = std::cell::RefCell::new(Vec::new());
    r.asks
        .apply(
            &app_caller(),
            ops::SESSION_MOVE,
            &json!({"consentId": id, "id": CODEX_SESSION, "tool": "codex", "account": to}),
            &|raw| {
                ran.borrow_mut().push(raw.clone());
                Ok(json!({"id": CODEX_SESSION, "followingActive": false}))
            },
        )
        .unwrap();
    assert_eq!(
        *ran.borrow(),
        vec![json!({"id": CODEX_SESSION, "tool": "codex", "account": C2})]
    );
}

#[test]
fn codex_move_back_to_active_translates_active_and_refuses_no_op() {
    let r = setup("codex-move-active");
    let err = r
        .ask("move", json!({"session": CODEX_SESSION, "to": "active"}))
        .unwrap_err();
    assert_eq!(reason(&err), "already_set");

    r.book
        .with(|w| w.codex_records.insert(CODEX_RAW.into(), C2.into()));
    let id = r.card("move", json!({"session": CODEX_SESSION, "to": "active"}));
    let ran = std::cell::RefCell::new(Vec::new());
    r.asks
        .apply(
            &app_caller(),
            ops::SESSION_MOVE,
            &json!({"consentId": id, "id": CODEX_SESSION, "tool": "codex", "account": "active"}),
            &|raw| {
                ran.borrow_mut().push(raw.clone());
                Ok(json!({"id": CODEX_SESSION, "followingActive": true}))
            },
        )
        .unwrap();
    assert_eq!(
        *ran.borrow(),
        vec![json!({"id": CODEX_SESSION, "tool": "codex", "account": "active"})]
    );
}

#[test]
fn codex_move_denial_runs_nothing_and_changes_since_refuse_as_stale() {
    let r = setup("codex-move-deny-stale");
    let to = r.codex(C2);
    let id = r.card("move", json!({"session": CODEX_SESSION, "to": to}));
    r.consent
        .answer(&app_caller(), &json!({"consentId": id, "decision": "deny"}))
        .unwrap();
    let err = r
        .asks
        .apply(
            &app_caller(),
            ops::SESSION_MOVE,
            &json!({"consentId": id, "id": CODEX_SESSION, "tool": "codex", "account": to}),
            &|_| panic!("must not run"),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Forbidden);

    let r1 = setup("codex-move-stale-record");
    let to1 = r1.codex(C2);
    let id = r1.card("move", json!({"session": CODEX_SESSION, "to": to1}));
    r1.book
        .with(|w| w.codex_records.insert(CODEX_RAW.into(), C1.into()));
    let err = r1
        .asks
        .apply(
            &app_caller(),
            ops::SESSION_MOVE,
            &json!({"consentId": id, "id": CODEX_SESSION, "tool": "codex", "account": to1}),
            &|_| panic!("stale must not run"),
        )
        .unwrap_err();
    assert_eq!(reason(&err), "stale");

    let r2 = setup("codex-move-stale-acct");
    let id2 = r2.card(
        "move",
        json!({"session": CODEX_SESSION, "to": r2.codex(C2)}),
    );
    r2.book
        .with(|w| w.codex_issues.insert(C2.into(), "signed_out".into()));
    let err = r2
        .asks
        .apply(
            &app_caller(),
            ops::SESSION_MOVE,
            &json!({"consentId": id2, "id": CODEX_SESSION, "tool": "codex", "account": r2.codex(C2)}),
            &|_| panic!("stale must not run"),
        )
        .unwrap_err();
    assert_eq!(reason(&err), "stale");

    let r3 = setup("codex-move-stale-session");
    let id3 = r3.card(
        "move",
        json!({"session": CODEX_SESSION, "to": r3.codex(C2)}),
    );
    r3.book.with(|w| w.codex_sessions.clear());
    let err = r3
        .asks
        .apply(
            &app_caller(),
            ops::SESSION_MOVE,
            &json!({"consentId": id3, "id": CODEX_SESSION, "tool": "codex", "account": r3.codex(C2)}),
            &|_| panic!("stale must not run"),
        )
        .unwrap_err();
    assert_eq!(reason(&err), "stale");
}

#[test]
fn codex_move_refuses_other_org_signed_out_busy_and_unsupported() {
    let r = setup("codex-move-refusals");
    r.book.with(|w| {
        w.providers[0]
            .1
            .accounts
            .push(ProviderAccount::new("c3c3-0003", "fay@else.com", None));
        w.listing[1]
            .1
            .push(("c3c3-0003".into(), Some(OTHER.into())));
    });
    let err = r
        .ask(
            "move",
            json!({"session": CODEX_SESSION, "to": r.codex("c3c3-0003")}),
        )
        .unwrap_err();
    assert_eq!(reason(&err), "never");

    r.book.with(|w| {
        w.codex_issues.insert(C2.into(), "signed_out".into());
    });
    let err = r
        .ask("move", json!({"session": CODEX_SESSION, "to": r.codex(C2)}))
        .unwrap_err();
    assert_eq!(reason(&err), "signed_out");

    r.book.with(|w| {
        w.codex_issues.clear();
        w.codex_busy.insert(CODEX_RAW.into(), "turn_running".into());
    });
    let err = r
        .ask("move", json!({"session": CODEX_SESSION, "to": r.codex(C2)}))
        .unwrap_err();
    assert_eq!(reason(&err), "turn_running");

    r.book.with(|w| {
        w.codex_busy.clear();
        w.codex_supported = false;
    });
    let err = r
        .ask("move", json!({"session": CODEX_SESSION, "to": r.codex(C2)}))
        .unwrap_err();
    assert_eq!(reason(&err), "unsupported");

    let lanes = r.asks.lanes_summary(&agent_caller());
    assert!(lanes["codexAccounts"].is_array());
    let text = lanes.to_string();
    assert!(!text.contains("dan@work.com"), "{text}");
    assert!(!text.contains("eve@work.com"), "{text}");
    assert!(!text.contains(C1), "{text}");
}

#[test]
fn codex_move_from_removed_account_uses_folder_org_and_refuses_when_closed() {
    let r = setup("codex-move-removed-org");
    let gone = "c9c9-gone";
    r.book
        .with(|w| w.codex_records.insert(CODEX_RAW.into(), gone.into()));
    let opened = r
        .asks
        .call(
            &agent_caller(),
            ops::ACCOUNTS_REQUEST,
            &json!({
                "action": "move",
                "args": {"session": CODEX_SESSION, "to": "active"},
            }),
        )
        .unwrap();
    assert_eq!(opened["state"], "waiting");
    assert!(!opened.to_string().contains(gone), "{opened}");

    let to_c2 = r.codex(C2);
    let opened_c2 = r
        .asks
        .call(
            &agent_caller(),
            ops::ACCOUNTS_REQUEST,
            &json!({
                "action": "move",
                "args": {"session": CODEX_SESSION, "to": to_c2},
            }),
        )
        .unwrap();
    assert_eq!(opened_c2["state"], "waiting");

    let r_other = setup("codex-move-removed-other-folder");
    r_other.book.with(|w| {
        w.codex_sessions = vec![codex_agent(CODEX_SESSION, "Other", THERE)];
        w.codex_records.insert(CODEX_RAW.into(), gone.into());
    });
    let err = r_other
        .ask("move", json!({"session": CODEX_SESSION, "to": "active"}))
        .unwrap_err();
    assert_eq!(reason(&err), "never");

    r.book.with(|w| w.closed = true);
    let err = r
        .ask("move", json!({"session": CODEX_SESSION, "to": "active"}))
        .unwrap_err();
    assert_eq!(reason(&err), "unknown_owner");
}

#[test]
fn codex_move_refuses_when_active_account_or_organization_changes_after_card_opens() {
    let r_active = setup("codex-move-stale-active");
    let to_c2 = r_active.codex(C2);
    let id = r_active.card("move", json!({"session": CODEX_SESSION, "to": to_c2}));
    r_active
        .book
        .with(|w| w.providers[0].1.active_id = Some(C2.into()));
    let err = r_active
        .asks
        .apply(
            &app_caller(),
            ops::SESSION_MOVE,
            &json!({"consentId": id, "id": CODEX_SESSION, "tool": "codex", "account": to_c2}),
            &|_| panic!("stale must not run"),
        )
        .unwrap_err();
    assert_eq!(reason(&err), "stale");

    let r_acct_org = setup("codex-move-stale-acct-org");
    let to_c2 = r_acct_org.codex(C2);
    let id = r_acct_org.card("move", json!({"session": CODEX_SESSION, "to": to_c2}));
    r_acct_org.book.with(|w| {
        let codex = w
            .listing
            .iter_mut()
            .find(|(k, _)| *k == Kind::Codex)
            .unwrap();
        codex.1.retain(|(k, _)| k != C2);
        codex.1.push((C2.into(), Some(OTHER.into())));
    });
    let err = r_acct_org
        .asks
        .apply(
            &app_caller(),
            ops::SESSION_MOVE,
            &json!({"consentId": id, "id": CODEX_SESSION, "tool": "codex", "account": to_c2}),
            &|_| panic!("stale must not run"),
        )
        .unwrap_err();
    assert_eq!(reason(&err), "stale");

    let r_folder_org = setup("codex-move-stale-folder-org");
    let to_c2 = r_folder_org.codex(C2);
    let id = r_folder_org.card("move", json!({"session": CODEX_SESSION, "to": to_c2}));
    r_folder_org.book.with(|w| {
        w.codex_sessions = vec![codex_agent(CODEX_SESSION, "Fix auth bug", THERE)];
    });
    let err = r_folder_org
        .asks
        .apply(
            &app_caller(),
            ops::SESSION_MOVE,
            &json!({"consentId": id, "id": CODEX_SESSION, "tool": "codex", "account": to_c2}),
            &|_| panic!("stale must not run"),
        )
        .unwrap_err();
    assert_eq!(reason(&err), "stale");
}

const GONE: &str = "c9c9-gone";

fn on_a_removed_account(tag: &str, organization: Option<&str>) -> Rig {
    let r = setup(tag);
    r.book.with(|w| {
        w.codex_records.insert(CODEX_RAW.into(), GONE.into());
        let owner = organization.map(str::to_owned);
        w.codex_orgs.insert(CODEX_RAW.into(), owner);
    });
    r
}

#[test]
fn a_removed_account_of_another_organization_opens_no_card() {
    let r = on_a_removed_account("codex-move-gone-other", Some(OTHER));
    for to in ["active".to_string(), r.codex(C2)] {
        let err = r
            .ask("move", json!({"session": CODEX_SESSION, "to": to}))
            .unwrap_err();
        assert_eq!(reason(&err), "never", "{to}");
        let told = json!({"message": err.message, "data": err.data}).to_string();
        for hidden in [GONE, OTHER, r.codex(GONE).as_str()] {
            assert!(!told.contains(hidden), "{hidden} leaked in {told}");
        }
    }
    assert!(r.inbox.items().is_empty());
}

#[test]
fn a_removed_account_of_no_known_organization_only_goes_back_to_the_active_one() {
    let r = on_a_removed_account("codex-move-gone-unknown", None);
    let err = r
        .ask("move", json!({"session": CODEX_SESSION, "to": r.codex(C2)}))
        .unwrap_err();
    assert_eq!(reason(&err), "unknown_owner");
    assert!(r.inbox.items().is_empty());
    r.card("move", json!({"session": CODEX_SESSION, "to": "active"}));
}

#[test]
fn a_card_for_a_removed_account_never_names_it() {
    let r = on_a_removed_account("codex-move-gone-words", Some(ORG));
    let to = r.codex(C2);
    let opened = r
        .ask("move", json!({"session": CODEX_SESSION, "to": to}))
        .unwrap();
    assert_eq!(opened["state"], "waiting");
    let id = opened["request"]["id"].as_str().unwrap();
    let row = r.row(id);
    let card = json!({"change": row.change, "facts": row.facts}).to_string();
    for told in [opened.to_string(), card] {
        for hidden in [GONE, r.codex(GONE).as_str()] {
            assert!(!told.contains(hidden), "{hidden} leaked in {told}");
        }
    }
    let facts = opened["request"]["facts"].as_array().unwrap();
    let line = facts
        .iter()
        .find(|f| f["line"] == "consent-account-move-codex")
        .unwrap();
    assert_eq!(line["args"]["before"], chat::codex_removed_account());
}

#[test]
fn an_agent_never_moves_a_session_while_the_record_is_damaged() {
    let r = setup("codex-move-damaged");
    r.book.with(|w| w.codex_damaged = true);
    for to in ["active".to_string(), r.codex(C2)] {
        let err = r
            .ask("move", json!({"session": CODEX_SESSION, "to": to}))
            .unwrap_err();
        assert_eq!(reason(&err), "unavailable", "{to}");
    }
}
