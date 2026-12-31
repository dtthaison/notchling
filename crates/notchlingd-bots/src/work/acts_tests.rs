use crate::bots_ops::tests::{reason, rig, Rig};
use crate::consent_testkit::agent_caller;
use notchling_local_api::ops;
use notchling_work::bots::{Resume, State, WorkItem};
use serde_json::{json, Value};

fn queued(r: &Rig, id: &str) {
    let item = WorkItem {
        id: id.to_string(),
        project: "p".to_string(),
        kind: "fix".to_string(),
        title: id.to_string(),
        state: State::Queued,
        origin: "app".to_string(),
        ..WorkItem::new("", "", "", "", 0)
    };
    r.store.insert_item(&item).unwrap();
}

fn proposed(r: &Rig, key: &str) -> String {
    r.propose("p", key)["id"].as_str().unwrap().to_string()
}

fn app_made(r: &Rig, key: &str) -> String {
    r.app(
        ops::WORK_PROPOSE,
        json!({"project": "p", "title": format!("Mine {key}"), "kind": "bug", "key": key}),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn state_of(r: &Rig, id: &str) -> String {
    r.app(ops::WORK_GET, json!({"id": id})).unwrap()["state"]
        .as_str()
        .unwrap()
        .to_string()
}

fn card_id(reply: &Value) -> String {
    reply["request"]["id"].as_str().unwrap().to_string()
}

fn allow(r: &Rig, card: &str) {
    r.c.consent.decide(card, true, None, "mac", None).unwrap();
    crate::ask_testkit::until("the card is applied", || {
        r.c.consent
            .get_row(card)
            .is_ok_and(|row| row.state.as_str() == "applied")
    });
}

#[test]
fn an_agent_approving_gets_a_card_and_nothing_changes_before_allow() {
    let r = rig("acts-approve", true);
    r.install("maintainer", "p");
    let id = proposed(&r, "k");
    let asked = r.agent(ops::WORK_APPROVE, json!({"id": id})).unwrap();
    assert_eq!(asked["state"], "waiting");
    assert_eq!(state_of(&r, &id), "proposed");
    allow(&r, &card_id(&asked));
    assert_eq!(state_of(&r, &id), "waiting_for_you:issue");
    let events = r.app(ops::WORK_GET, json!({"id": id})).unwrap()["events"].clone();
    let last = events.as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["card"], json!(card_id(&asked)));
    assert_eq!(last["by"], "mac");
}

#[test]
fn an_agent_rejects_its_own_proposal_freely_and_nobody_elses() {
    let r = rig("acts-reject", true);
    r.install("maintainer", "p");
    let own = proposed(&r, "own");
    let done = r.agent(ops::WORK_REJECT, json!({"id": own})).unwrap();
    assert_eq!(done["state"], "closed");
    let other = app_made(&r, "other");
    let asked = r.agent(ops::WORK_REJECT, json!({"id": other})).unwrap();
    assert_eq!(asked["state"], "waiting");
    assert_eq!(state_of(&r, &other), "proposed");
    allow(&r, &card_id(&asked));
    assert_eq!(state_of(&r, &other), "closed");
}

#[test]
fn stop_holds_and_keeps_the_state_and_retry_clears_it() {
    let r = rig("acts-stop", true);
    r.install("maintainer", "p");
    let id = proposed(&r, "k");
    let stopped = r.agent(ops::WORK_STOP, json!({"id": id})).unwrap();
    assert_eq!(stopped["held"], true);
    assert_eq!(stopped["state"], "proposed");
    let got = r.app(ops::WORK_GET, json!({"id": id})).unwrap();
    assert_eq!(got["held"], true);
    assert!(r.store.acquire(&id, "run-x", 1_000_000, 60_000).is_err());
    let asked = r.agent(ops::WORK_RETRY, json!({"id": id})).unwrap();
    assert_eq!(asked["state"], "waiting");
    assert_eq!(
        r.app(ops::WORK_GET, json!({"id": id})).unwrap()["held"],
        true
    );
    allow(&r, &card_id(&asked));
    assert_eq!(
        r.app(ops::WORK_GET, json!({"id": id})).unwrap()["held"],
        false
    );
    assert_eq!(state_of(&r, &id), "proposed");
}

#[test]
fn stopping_a_finished_item_is_refused() {
    let r = rig("acts-stop-done", true);
    r.install("maintainer", "p");
    let id = app_made(&r, "k");
    r.app(ops::WORK_REJECT, json!({"id": id})).unwrap();
    assert_eq!(
        reason(r.agent(ops::WORK_STOP, json!({"id": id})).unwrap_err()),
        "bad_state"
    );
}

#[test]
fn lowering_priority_is_free_and_raising_asks() {
    let r = rig("acts-priority", true);
    r.install("maintainer", "p");
    let id = proposed(&r, "k");
    let low = r
        .agent(ops::WORK_PRIORITY_SET, json!({"id": id, "priority": "low"}))
        .unwrap();
    assert_eq!(low["priority"], "low");
    let asked = r
        .agent(
            ops::WORK_PRIORITY_SET,
            json!({"id": id, "priority": "high"}),
        )
        .unwrap();
    assert_eq!(asked["state"], "waiting");
    assert_eq!(
        r.app(ops::WORK_GET, json!({"id": id})).unwrap()["priority"],
        "low"
    );
    allow(&r, &card_id(&asked));
    assert_eq!(
        r.app(ops::WORK_GET, json!({"id": id})).unwrap()["priority"],
        "high"
    );
}

#[test]
fn an_agent_steer_waits_for_allow_and_never_answers() {
    let r = rig("acts-steer", true);
    r.install("maintainer", "p");
    let id = proposed(&r, "k");
    let args = json!({"id": id, "text": "use the old API", "key": "s1"});
    let asked = r.agent(ops::WORK_STEER, args.clone()).unwrap();
    assert_eq!(asked["state"], "waiting");
    let again = r.agent(ops::WORK_STEER, args.clone()).unwrap();
    assert_eq!(card_id(&again), card_id(&asked));
    let mut other = args.clone();
    other["text"] = json!("something else");
    assert_eq!(
        reason(r.agent(ops::WORK_STEER, other).unwrap_err()),
        "key_reused"
    );
    let has_steer = |r: &Rig| {
        r.app(ops::WORK_GET, json!({"id": id})).unwrap()["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["kind"] == "steer")
    };
    assert!(!has_steer(&r));
    allow(&r, &card_id(&asked));
    assert!(has_steer(&r));
    let mut answer = args;
    answer["answer"] = json!(true);
    answer["key"] = json!("s2");
    assert_eq!(
        reason(r.agent(ops::WORK_STEER, answer).unwrap_err()),
        "answer_app_only"
    );
}

#[test]
fn an_app_steer_with_one_key_makes_one_note_and_an_answer_needs_a_blocked_item() {
    let r = rig("acts-steer-app", true);
    r.install("maintainer", "p");
    let id = proposed(&r, "k");
    let args = json!({"id": id, "text": "go left", "key": "s1"});
    r.app(ops::WORK_STEER, args.clone()).unwrap();
    r.app(ops::WORK_STEER, args).unwrap();
    let steers = r.app(ops::WORK_GET, json!({"id": id})).unwrap()["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["kind"] == "steer")
        .count();
    assert_eq!(steers, 1);
    assert_eq!(
        reason(
            r.app(
                ops::WORK_STEER,
                json!({"id": id, "text": "yes", "key": "s2", "answer": true})
            )
            .unwrap_err()
        ),
        "bad_state"
    );
    let blocked = WorkItem {
        id: "w-blocked".to_string(),
        project: "p".to_string(),
        kind: "fix".to_string(),
        title: "blocked".to_string(),
        state: State::Blocked(Resume::Planning),
        origin: "app".to_string(),
        ..WorkItem::new("", "", "", "", 0)
    };
    r.store.insert_item(&blocked).unwrap();
    r.store
        .put_report(
            &notchling_work::bots::reports::Report {
                run: "run-q".to_string(),
                item: "w-blocked".to_string(),
                outcome: "blocked".to_string(),
                summary: String::new(),
                result_sha: None,
                question: Some("Which way?".to_string()),
                choices: Some(json!(["left", "right"]).to_string()),
                at: 5,
            },
            "bot",
        )
        .unwrap();
    let seen = r.app(ops::WORK_GET, json!({"id": "w-blocked"})).unwrap();
    assert_eq!(seen["question"], "Which way?");
    assert_eq!(seen["choices"], json!(["left", "right"]));
    let agent_view = r.agent(ops::WORK_GET, json!({"id": "w-blocked"})).unwrap();
    assert!(agent_view.get("question").is_none());
    let answered = r
        .app(
            ops::WORK_STEER,
            json!({"id": "w-blocked", "text": "left", "key": "a1", "answer": true}),
        )
        .unwrap();
    assert_eq!(answered["state"], "planning");
}

#[test]
fn an_agents_reads_never_carry_a_proposals_words_and_the_app_gets_them() {
    let r = rig("acts-words", true);
    r.install("maintainer", "p");
    let id = r
        .agent(
            ops::WORK_PROPOSE,
            json!({"project": "p", "title": "Rotate the secret token", "why": "because secret",
                "kind": "bug", "key": "w1"}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let listed = r.agent(ops::WORK_LIST, json!({})).unwrap().to_string();
    let got = r
        .agent(ops::WORK_GET, json!({"id": id}))
        .unwrap()
        .to_string();
    for text in [&listed, &got] {
        assert!(!text.contains("Rotate"), "{text}");
        assert!(!text.contains("because secret"), "{text}");
    }
    let app = r.app(ops::WORK_GET, json!({"id": id})).unwrap();
    assert_eq!(app["title"], "Rotate the secret token");
    assert!(app["notes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["text"] == "because secret"));
    assert_eq!(app["since"], app["createdMs"]);
}

#[test]
fn every_op_refuses_an_item_of_another_organization() {
    let r = rig("acts-org", true);
    for (project, org) in [("mine", "org-a"), ("theirs", "org-b")] {
        r.app(
            ops::BOTS_INSTALL,
            json!({"template": "review-only", "project": project, "organization": org}),
        )
        .unwrap();
    }
    let theirs = r
        .app(
            ops::WORK_PROPOSE,
            json!({"project": "theirs", "title": "T", "kind": "bug", "key": "k"}),
        )
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    r.c.who.lock().unwrap().organization = Some("org-a".to_string());
    for (op, extra) in [
        (ops::WORK_GET, json!({})),
        (ops::WORK_NOTE, json!({"text": "x"})),
        (ops::WORK_STOP, json!({})),
        (ops::WORK_PARK, json!({})),
        (ops::WORK_APPROVE, json!({})),
        (ops::WORK_REJECT, json!({})),
        (ops::WORK_RETRY, json!({})),
        (ops::WORK_PRIORITY_SET, json!({"priority": "high"})),
        (ops::WORK_STEER, json!({"text": "x", "key": "k"})),
        (ops::WORK_TASK_ADD, json!({"title": "x"})),
        (ops::WORK_REPORT, json!({"outcome": "pass"})),
    ] {
        let mut args = extra;
        args["id"] = json!(theirs);
        assert_eq!(reason(r.agent(op, args).unwrap_err()), "no_item", "{op}");
    }
    assert!(r.agent(ops::WORK_LIST, json!({})).unwrap()["items"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn park_and_stop_answer_with_the_switch_off_and_the_rest_do_not() {
    let r = rig("acts-switch", true);
    r.install("maintainer", "p");
    let id = proposed(&r, "k");
    queued(&r, "w-q");
    let other = "w-q".to_string();
    r.switch.set(false);
    assert_eq!(
        reason(
            r.agent(
                ops::WORK_PRIORITY_SET,
                json!({"id": id, "priority": "high"})
            )
            .unwrap_err()
        ),
        "switch_off"
    );
    assert_eq!(
        reason(r.agent(ops::WORK_APPROVE, json!({"id": id})).unwrap_err()),
        "switch_off"
    );
    assert!(r.agent(ops::WORK_STOP, json!({"id": id})).is_ok());
    assert!(r.agent(ops::WORK_PARK, json!({"id": other})).is_ok());
    assert!(r.agent(ops::WORK_LIST, json!({})).is_ok());
}

#[test]
fn park_keeps_until_and_retry_brings_the_item_back() {
    let r = rig("acts-park", true);
    r.install("maintainer", "p");
    queued(&r, "w-q");
    let id = "w-q".to_string();
    let until = r.clock.load(std::sync::atomic::Ordering::SeqCst) + 3_600_000;
    let parked = r
        .agent(ops::WORK_PARK, json!({"id": id, "until": until}))
        .unwrap();
    assert_eq!(parked["shown"], "parked");
    assert_eq!(parked["untilMs"], until);
    let back = r.app(ops::WORK_RETRY, json!({"id": id})).unwrap();
    assert_eq!(back["shown"], "queued");
    assert_eq!(
        reason(
            r.agent(ops::WORK_PARK, json!({"id": id, "until": 5}))
                .unwrap_err()
        ),
        "bad_value"
    );
}

#[test]
fn the_stop_notice_has_one_resume_and_no_item_words() {
    let item = crate::work_stop::stopped_item("p", "w-1", 10);
    assert_eq!(item.id, "bot-stop:w-1");
    assert_eq!(item.actions.len(), 1);
    assert_eq!(
        item.actions[0].id,
        notchling_engine::inbox::ActionId::Continue
    );
    assert!(item.title.contains('p'));
}

#[test]
fn a_change_is_told_on_the_work_topic_and_to_the_proposing_session() {
    let r = rig("acts-topics", true);
    let room = std::sync::Arc::new(crate::acting_ops_tests::FakeRoom::default());
    r.ops.bind_room(room.clone());
    r.install("maintainer", "p");
    let id = proposed(&r, "k");
    let events = room.events.lock().unwrap().clone();
    let (event, data) = events.last().unwrap();
    assert_eq!(event, "work.changed");
    assert_eq!(data["id"], json!(id));
    assert_eq!(data["item"]["shown"], "proposed");
    let scoped = room.scoped.lock().unwrap().clone();
    let (owner, topic, _, body) = scoped.last().unwrap();
    assert_eq!(owner, "parent");
    assert_eq!(topic, "mine.work");
    assert_eq!(body["item"], json!(id));
    assert!(body.get("title").is_none());
    assert_eq!(
        crate::op_group::OpGroup::topic_tier(r.ops.as_ref(), "work"),
        Some(notchling_local_api::Tier::App)
    );
    let _ = agent_caller();
}

fn card_change(r: &Rig, reply: &Value) -> Value {
    r.c.consent.get_row(&card_id(reply)).unwrap().change
}

#[test]
fn work_cards_carry_the_item_title_and_a_priority_card_the_priority_now() {
    let r = rig("acts-card-title", true);
    r.install("maintainer", "p");
    let id = app_made(&r, "k");
    for op in [ops::WORK_APPROVE, ops::WORK_REJECT] {
        let asked = r.agent(op, json!({"id": id, "key": op})).unwrap();
        assert_eq!(card_change(&r, &asked)["title"], "Mine k", "{op}");
    }
    r.app(ops::WORK_PRIORITY_SET, json!({"id": id, "priority": "low"}))
        .unwrap();
    let asked = r
        .agent(
            ops::WORK_PRIORITY_SET,
            json!({"id": id, "priority": "high"}),
        )
        .unwrap();
    let change = card_change(&r, &asked);
    assert_eq!(change["title"], "Mine k");
    assert_eq!(change["from"], "low");
    assert_eq!(change["apply"]["args"]["priority"], "high");
    let row = r.c.consent.get_row(&card_id(&asked)).unwrap();
    assert!(r.c.consent.project(&row, true)["change"]
        .get("title")
        .is_none());
}

mod filing {
    use super::*;
    use crate::bots_publish::RealPublish;
    use crate::bots_publish_probe::tests::FakeKeys;
    use crate::switches::SwitchFlag;
    use notchling_work::bots::review_state::ProjectRepo;
    use notchling_work::github::write::{AppClient, WriteTransport};
    use notchling_work::github::write_fake::{FakeWrite, FAKE_JWT, FAKE_TOKEN};
    use std::sync::Arc;

    fn mapped(r: &Rig) {
        r.store
            .set_project_repo(&ProjectRepo {
                project: "p".into(),
                repo: "owner/name".into(),
                root: "/tmp/none".into(),
                trusted: vec![],
            })
            .unwrap();
    }

    fn bound(r: &Rig) -> Arc<FakeWrite> {
        let write = Arc::new(FakeWrite::new("owner/name"));
        let transport: Arc<dyn WriteTransport> = write.clone();
        r.ops.bind_publisher(Arc::new(RealPublish::new(
            r.store.clone(),
            AppClient::new(transport),
            Arc::new(FakeKeys),
            [
                r.switch.clone(),
                SwitchFlag::in_memory("vault", "The vault is off.", true),
            ],
            std::env::temp_dir(),
            Arc::new(|| 1_800_000_000_000),
        )));
        write
    }

    #[test]
    fn approve_files_one_issue_with_the_marker_and_attaches_it() {
        let r = rig("filing-one", true);
        r.install("maintainer", "p");
        mapped(&r);
        let write = bound(&r);
        let id = proposed(&r, "k");
        let done = r.app(ops::WORK_APPROVE, json!({"id": id})).unwrap();
        assert_eq!(done["state"], "waiting_for_you:issue");
        assert_eq!(done["form"], Value::Null);
        let number = done["filed"]["number"].as_u64().unwrap();
        let issues = write.issues();
        assert_eq!(issues.len(), 1);
        assert!(issues[0]["body"]
            .as_str()
            .unwrap()
            .contains(&format!("<!-- notchling:item={id} -->")));
        let item = r.store.get_item(&id).unwrap().unwrap();
        assert_eq!(item.issue, Some(number as i64));
        assert_eq!(item.origin, "proposal");
        let item = r.store.get_item(&id).unwrap().unwrap();
        let again = r.ops.file_issue(&item).unwrap();
        assert_eq!(again.0, number);
        assert_eq!(write.issues().len(), 1);
        for secret in [FAKE_TOKEN, FAKE_JWT] {
            assert!(!done.to_string().contains(secret));
        }
    }

    #[test]
    fn startup_attaches_a_completed_issue_without_republishing() {
        let r = rig("filing-reconcile", true);
        r.install("maintainer", "p");
        mapped(&r);
        let write = bound(&r);
        let id = proposed(&r, "k");
        r.store
            .apply_by(
                &id,
                notchling_work::bots::ItemEvent::Approved,
                1,
                None,
                &notchling_work::bots::Actor::code(),
            )
            .unwrap();
        let item = r.store.get_item(&id).unwrap().unwrap();
        let done = r
            .ops
            .publisher
            .get()
            .unwrap()
            .publish(crate::bots_build_ports::PublishRequest {
                item: crate::bots_build_ports::BuildItem {
                    organization: item.organization.clone(),
                    project: item.project.clone(),
                    item: id.clone(),
                    run: None,
                },
                repo: "owner/name".into(),
                state: State::Proposed,
                attempt: 0,
                step: notchling_work::bots::Detail::Publishing,
                ordinal: None,
                action: crate::bots_build_ports::PublishAction::Issue {
                    title: "Proposal".into(),
                    body: "For review.".into(),
                },
            })
            .unwrap();
        assert_eq!(r.store.get_item(&id).unwrap().unwrap().issue, None);
        let calls = write.calls();
        let start = || {
            crate::bots_ops::BotsOps::new(
                r.store.clone(),
                r.ops.consent.clone(),
                r.switch.clone(),
                r.ops.now.clone(),
            )
        };
        let _started = start();
        let attached = r.store.get_item(&id).unwrap().unwrap();
        assert_eq!(attached.issue, done.number.map(|number| number as i64));
        assert_eq!(attached.origin, "proposal");
        let _restarted = start();
        assert_eq!(r.store.get_item(&id).unwrap().unwrap().rev, attached.rev);
        assert_eq!(write.calls(), calls);
    }

    #[test]
    fn without_a_publisher_approve_gives_the_form_url_and_says_why() {
        let r = rig("filing-none", true);
        r.install("maintainer", "p");
        mapped(&r);
        let id = proposed(&r, "k");
        let done = r.app(ops::WORK_APPROVE, json!({"id": id})).unwrap();
        assert_eq!(done["state"], "waiting_for_you:issue");
        assert_eq!(done["filed"]["error"], "no_publisher");
        let form = done["form"].as_str().unwrap();
        assert!(form.starts_with("https://github.com/owner/name/issues/new?"));
        assert!(form.contains("notchling%3Aitem%3D"));
    }

    #[test]
    fn a_publisher_that_refuses_leaves_the_approval_and_the_form_url() {
        let r = rig("filing-refused", true);
        r.install("maintainer", "p");
        mapped(&r);
        let write = bound(&r);
        write.reject_token();
        let id = proposed(&r, "k");
        let done = r.app(ops::WORK_APPROVE, json!({"id": id})).unwrap();
        assert_eq!(done["state"], "waiting_for_you:issue");
        assert!(done["filed"]["error"].is_string());
        assert!(done["form"].is_string());
        assert!(write.issues().is_empty());
        assert_eq!(r.store.get_item(&id).unwrap().unwrap().issue, None);
    }
}

#[test]
fn a_refused_resume_says_why() {
    let r = rig("acts-resume-refused", true);
    let tmp = crate::limits_ops_tests::TempDir::new("acts-resume-refused");
    let inbox = crate::inbox_ops::InboxOps::new(
        tmp.path("inbox"),
        std::sync::Arc::new(crate::acting_ops_tests::FakeRoom::default()),
    );
    r.ops.bind_inbox(inbox.clone());
    queued(&r, "q");
    r.ops
        .raise_stopped(&r.store.get_item("q").unwrap().unwrap());
    let press = |by: &str| {
        let action = notchling_engine::inbox::ActionId::Continue;
        let out = inbox.decide("bot-stop:q", action, by).unwrap();
        assert!(!out.answered);
        let card = inbox.own_item("bot-stop:q").unwrap();
        card.note.unwrap_or_default()
    };
    assert_eq!(press("phone"), notchling_locale::inbox::refused_mac_only());
    assert_eq!(press("mac"), notchling_locale::inbox::refused_work());
}
