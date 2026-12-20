use super::*;
use crate::bots_build_ports::{BuildItem, Publish, PublishAction, PublishRequest};
use crate::bots_ops::tests::rig as ops_rig;
use crate::bots_publish_probe::tests as probe_rig;
use crate::consent_testkit::{agent_caller, app_caller};
use notchling_engine::bots::machine::{Detail, State};
use notchling_engine::bots::review_state::ProjectRepo;
use notchling_engine::github::write_fake::{FAKE_JWT, FAKE_TOKEN};

#[test]
fn the_ops_have_the_tiers_the_plan_names() {
    let r = ops_rig("publishes-tiers", true);
    let probe = probe_rig::rig(Ok(probe_rig::target()));
    let group = PublishOps::new(r.store.clone(), r.ops.clone(), probe.probe);
    assert_eq!(group.spec(ops::BOTS_PUBLISHES), Some(OpSpec::AGENT_READ));
    assert_eq!(
        group.spec(ops::BOTS_PUBLISH_PROBE),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(group.spec(ops::BOTS_CHECKS), None);
}

#[test]
fn an_agent_probes_dry_for_free_and_a_live_probe_asks_on_one_card() {
    let r = ops_rig("publishes-agent", true);
    let probe = probe_rig::rig(Ok(probe_rig::target()));
    let group = PublishOps::new(r.store.clone(), r.ops.clone(), probe.probe);
    r.store
        .set_project_repo(&ProjectRepo {
            project: "p".to_string(),
            repo: "owner/p".to_string(),
            root: "/work/p".to_string(),
            trusted: Vec::new(),
        })
        .unwrap();
    r.c.who.lock().unwrap().folder = Some("/work/p".to_string());
    let dry = group
        .call(
            &agent_caller(),
            ops::BOTS_PUBLISH_PROBE,
            &json!({"issue": 9, "project": "p"}),
        )
        .expect("dry run");
    assert_eq!(dry["live"], false, "{dry}");
    assert_eq!(dry["acted"], false, "{dry}");
    assert_eq!(dry["state"], "done", "{dry}");
    assert!(crate::jobs_cli::free_reply(&dry), "{dry}");
    let asked = group
        .call(
            &agent_caller(),
            ops::BOTS_PUBLISH_PROBE,
            &json!({"issue": 9, "live": true, "project": "p"}),
        )
        .expect("card");
    assert_eq!(asked["state"], "waiting", "{asked}");
    assert_eq!(asked["request"]["kind"], "bot_change");
    let id = asked["request"]["id"].as_str().unwrap();
    let row = r.c.consent.get_row(id).unwrap();
    assert_eq!(row.change["apply"]["op"], ops::BOTS_PUBLISH_PROBE);
    assert_eq!(row.change["apply"]["args"]["live"], true);
    assert_eq!(row.change["project"], "p");
    assert!(!crate::jobs_cli::free_reply(&asked));
    assert_eq!(
        group
            .call(
                &agent_caller(),
                ops::BOTS_PUBLISH_PROBE,
                &json!({"issue": 9, "live": true}),
            )
            .unwrap_err()
            .code,
        notchling_local_api::ErrorCode::BadRequest
    );
}

#[test]
fn the_live_probe_card_names_the_repository_and_what_it_posts() {
    let r = ops_rig("publishes-card-words", true);
    let probe = probe_rig::rig(Ok(probe_rig::target()));
    let group = PublishOps::new(r.store.clone(), r.ops.clone(), probe.probe);
    r.store
        .set_project_repo(&ProjectRepo {
            project: "p".to_string(),
            repo: "owner/p".to_string(),
            root: "/work/p".to_string(),
            trusted: Vec::new(),
        })
        .unwrap();
    r.c.who.lock().unwrap().folder = Some("/work/p".to_string());
    let asked = group
        .call(
            &agent_caller(),
            ops::BOTS_PUBLISH_PROBE,
            &json!({"issue": 9, "live": true, "project": "p"}),
        )
        .unwrap();
    let row =
        r.c.consent
            .get_row(asked["request"]["id"].as_str().unwrap())
            .unwrap();
    assert_eq!(row.facts[0]["line"], "consent-bots-publish-probe-live");
    assert_eq!(row.facts[0]["args"]["repo"], probe_rig::target().repo);
    assert_eq!(row.facts[0]["args"]["issue"], "9");
    assert_eq!(row.facts[0]["args"]["project"], "p");
}

#[test]
fn an_agents_probe_stays_inside_its_organization_and_project() {
    let r = ops_rig("publishes-scope", true);
    r.install("review-only", "p");
    let probe = probe_rig::rig(Ok(probe_rig::target()));
    let group = PublishOps::new(r.store.clone(), r.ops.clone(), probe.probe);
    let call = |args: Value| group.call(&agent_caller(), ops::BOTS_PUBLISH_PROBE, &args);
    assert_eq!(
        crate::bots_ops::tests::reason(call(json!({"issue": 9})).unwrap_err()),
        "no_project"
    );
    assert_eq!(
        call(json!({"issue": 9, "project": 7})).unwrap_err().code,
        notchling_local_api::ErrorCode::BadRequest
    );
    r.store
        .set_project_repo(&ProjectRepo {
            project: "p".to_string(),
            repo: "owner/p".to_string(),
            root: "/work/p".to_string(),
            trusted: Vec::new(),
        })
        .unwrap();
    r.c.who.lock().unwrap().folder = Some("/work/p/src".to_string());
    let dry = call(json!({"issue": 9})).expect("own project");
    assert!(crate::jobs_cli::free_reply(&dry), "{dry}");
    r.install("review-only", "q");
    r.store
        .set_project_repo(&ProjectRepo {
            project: "q".to_string(),
            repo: "owner/q".to_string(),
            root: "/work/q".to_string(),
            trusted: Vec::new(),
        })
        .unwrap();
    assert_eq!(
        crate::bots_ops::tests::reason(call(json!({"issue": 9, "project": "q"})).unwrap_err()),
        "not_own_project"
    );
    assert_eq!(
        call(json!({"project": "p", "dryRun": true}))
            .unwrap_err()
            .code,
        notchling_local_api::ErrorCode::BadRequest
    );
    r.c.who.lock().unwrap().organization = Some("org-a".to_string());
    assert_eq!(
        crate::bots_ops::tests::reason(call(json!({"issue": 9, "project": "p"})).unwrap_err()),
        "no_project"
    );
    assert_eq!(
        crate::bots_ops::tests::reason(call(json!({"issue": 9})).unwrap_err()),
        "no_project"
    );
}

#[test]
fn publishes_pages_newest_first_and_never_holds_a_body_or_secret() {
    let r = ops_rig("publishes-page", true);
    let probe = probe_rig::rig(Ok(probe_rig::target()));
    let store = probe.store.clone();
    let group = PublishOps::new(store, r.ops.clone(), probe.probe);
    let done = group
        .call(
            &app_caller(),
            ops::BOTS_PUBLISH_PROBE,
            &json!({"issue": 9, "live": true}),
        )
        .expect("probe");
    assert_eq!(done["ok"], true, "{done}");
    let mut seen: Vec<String> = Vec::new();
    let mut before = None;
    loop {
        let mut args = json!({"limit": 3});
        if let Some(cursor) = &before {
            args["before"] = json!(cursor);
        }
        let page = group
            .call(&agent_caller(), ops::BOTS_PUBLISHES, &args)
            .expect("page");
        for row in page["rows"].as_array().expect("rows") {
            for name in row.as_object().expect("object").keys() {
                assert!(
                    [
                        "key", "item", "action", "target", "state", "sha", "number", "url", "at",
                        "error"
                    ]
                    .contains(&name.as_str()),
                    "{name}"
                );
            }
            seen.push(row["key"].as_str().expect("key").to_string());
        }
        match page["next"].as_str() {
            Some(cursor) => before = Some(cursor.to_string()),
            None => break,
        }
    }
    assert_eq!(seen.len(), 7);
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 7);
    let none = group
        .call(
            &agent_caller(),
            ops::BOTS_PUBLISHES,
            &json!({"item": "other"}),
        )
        .expect("none");
    assert!(none["rows"].as_array().expect("rows").is_empty());
}

#[test]
fn publishes_refuses_a_bad_limit_or_cursor() {
    let r = ops_rig("publishes-bad", true);
    let probe = probe_rig::rig(Ok(probe_rig::target()));
    let group = PublishOps::new(r.store.clone(), r.ops.clone(), probe.probe);
    for args in [
        json!({"limit": 0}),
        json!({"limit": 201}),
        json!({"limit": "5"}),
        json!({"before": "nocolon"}),
        json!({"before": "x:y"}),
        json!({"before": 5}),
    ] {
        let error = group
            .call(&agent_caller(), ops::BOTS_PUBLISHES, &args)
            .expect_err("refused");
        assert_eq!(
            error.code,
            notchling_local_api::ErrorCode::BadRequest,
            "{args}"
        );
    }
}

#[test]
fn the_store_targets_pick_the_one_project_that_has_a_repository() {
    let r = ops_rig("publishes-targets", true);
    let targets = crate::bots_publish_probe::StoreTargets::new(r.store.clone());
    use crate::bots_publish_probe::Targets;
    assert_eq!(targets.pick(None), Err("no_project"));
    r.install("maintainer", "p");
    assert_eq!(targets.pick(None), Err("no_project"));
    r.store
        .set_project_repo(&ProjectRepo {
            project: "p".into(),
            repo: "owner/name".into(),
            root: "/tmp/none".into(),
            trusted: vec![],
        })
        .expect("repo");
    let one = targets.pick(None).expect("one");
    assert_eq!(
        (one.project.as_str(), one.repo.as_str()),
        ("p", "owner/name")
    );
    r.install("maintainer", "q");
    r.store
        .set_project_repo(&ProjectRepo {
            project: "q".into(),
            repo: "owner/other".into(),
            root: "/tmp/none".into(),
            trusted: vec![],
        })
        .expect("repo");
    assert_eq!(targets.pick(None), Err("which_project"));
    assert_eq!(targets.pick(Some("q")).expect("q").repo, "owner/other");
}

#[test]
fn no_reply_row_or_error_of_a_full_fake_run_holds_the_key_or_a_token() {
    let r = ops_rig("publishes-leak", true);
    let probe = probe_rig::rig(Ok(probe_rig::target()));
    let (store, write, port) = (probe.store.clone(), probe.write.clone(), probe.port.clone());
    let group = PublishOps::new(store.clone(), r.ops.clone(), probe.probe);
    let mut seen: Vec<String> = Vec::new();
    let request = |action: PublishAction, repo: &str| PublishRequest {
        item: BuildItem {
            organization: "o".into(),
            project: "p".into(),
            item: "w-leak".into(),
            run: None,
        },
        repo: repo.into(),
        state: State::Proposed,
        attempt: 0,
        step: Detail::Publishing,
        ordinal: None,
        action,
    };
    for args in [json!({"issue": 9}), json!({"issue": 9, "live": true})] {
        let reply = group
            .call(&app_caller(), ops::BOTS_PUBLISH_PROBE, &args)
            .expect("probe");
        seen.push(reply.to_string());
    }
    let filed = port
        .publish(request(
            PublishAction::Issue {
                title: "Leak check".into(),
                body: "Nothing secret here.".into(),
            },
            "owner/name",
        ))
        .expect("issue");
    seen.push(format!("{filed:?}"));
    let refused = port
        .publish(request(
            PublishAction::Comment {
                number: 9,
                body: "-----BEGIN PRIVATE KEY-----".into(),
            },
            "owner/name",
        ))
        .expect_err("a key shaped body is refused");
    seen.push(format!("{refused:?}"));
    let bad = port
        .publish(request(
            PublishAction::Comment {
                number: 9,
                body: "x".into(),
            },
            "not a repo",
        ))
        .expect_err("bad repo");
    seen.push(format!("{bad:?}"));
    let mut before = None;
    loop {
        let mut args = json!({"limit": 4});
        if let Some(cursor) = &before {
            args["before"] = json!(cursor);
        }
        let page = group
            .call(&agent_caller(), ops::BOTS_PUBLISHES, &args)
            .expect("page");
        seen.push(page.to_string());
        match page["next"].as_str() {
            Some(cursor) => before = Some(cursor.to_string()),
            None => break,
        }
    }
    let rows = store
        .publishes(notchling_engine::bots::publish_ledger::Query {
            organization: None,
            item: None,
            project: None,
            limit: 200,
            before: None,
        })
        .expect("rows");
    assert!(rows.len() >= 8);
    seen.push(format!("{rows:?}"));
    for secret in [FAKE_TOKEN, FAKE_JWT] {
        for text in &seen {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
        assert!(!write.seen_anywhere(secret));
    }
    assert!(!write.seen_anywhere("PRIVATE KEY"));
}
