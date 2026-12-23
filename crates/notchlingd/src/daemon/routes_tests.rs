mod accounts {
    use crate::accounts_ops_tests::*;
    use crate::acting_ops_tests::app;
    use crate::daemon::Ops;
    use crate::switches::ACCOUNTS_OFF;
    use notchling_engine::accounts::fake::{PanicHttp, PanicKeychain};
    use notchling_local_api::Tier;
    use notchling_local_api::{ops, Handler, OpSpec};
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn the_daemon_routes_the_groups_ops_and_keeps_their_topic_for_the_app() {
        use crate::switches::{SwitchOps, Switches};
        let w = world(
            "routes",
            false,
            Arc::new(PanicKeychain),
            Arc::new(PanicHttp),
        );
        let switches = Arc::new(Switches::off());
        let daemon = Ops::new(Arc::new(std::sync::Mutex::new(json!([]))))
            .with_group(Arc::new(SwitchOps::new(switches.clone(), w.room.clone())))
            .with_group(Arc::new(w.ops));
        assert_eq!(daemon.spec(ops::SETTINGS_SET_SWITCH), Some(OpSpec::APP));
        assert_eq!(
            daemon.spec(ops::SETTINGS_SWITCHES),
            Some(OpSpec::AGENT_READ)
        );
        assert_eq!(daemon.spec(ops::LANES_SWITCH), Some(OpSpec::APP));
        assert_eq!(daemon.topics(), &["sessions", "settings", "accounts"]);
        assert_eq!(daemon.topic_tier("accounts"), Tier::App);
        let e = daemon
            .call(&app(), ops::ACCOUNTS_SWITCH, &json!({"id": ID1}))
            .unwrap_err();
        assert_eq!(e.message, ACCOUNTS_OFF);
        let on = daemon
            .call(
                &app(),
                ops::SETTINGS_SET_SWITCH,
                &json!({"switch": "vault", "on": true}),
            )
            .unwrap();
        assert_eq!(on, json!({"switch": "vault", "on": true}));
        assert!(switches.vault.is_on() && !switches.accounts.is_on());
    }
}

mod agy {
    use crate::acting::ACTING_OFF;
    use crate::acting_ops_tests::app;
    use crate::agy_ops::tests::*;
    use crate::agy_ops::{CONVERSATION, OPEN, SEND, SESSIONS};
    use crate::daemon::Ops;

    use notchling_local_api::{ErrorCode, Handler, OpSpec};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_daemons_handler_routes_them_with_their_tiers() {
        let rig = rig(false);
        let ops = Ops::new(Arc::new(Mutex::new(json!([])))).with_agy(rig.ops);
        assert_eq!(ops.spec(SESSIONS), Some(OpSpec::AGENT_READ));
        assert_eq!(ops.spec(SEND), Some(OpSpec::APP));
        assert!(ops.call(&app(), SESSIONS, &json!({})).is_ok());
        let off = ops.call(&app(), OPEN, &json!({"id": ROW})).unwrap_err();
        assert_eq!(
            (off.code, off.message.as_str()),
            (ErrorCode::Forbidden, ACTING_OFF)
        );
    }

    #[test]
    fn the_daemon_reads_a_loaded_antigravity_conversation() {
        let rig = rig(true);
        rig.loaded();
        let ops = Ops::new(Arc::new(Mutex::new(json!([])))).with_agy(rig.ops);
        assert_eq!(ops.spec(CONVERSATION), Some(OpSpec::APP));
        let read = ops.call(&app(), CONVERSATION, &json!({"id": ROW})).unwrap();
        assert_eq!(read["open"], true);
    }
}

mod codex {
    use crate::acting::ACTING_OFF;
    use crate::acting_ops_tests::code;
    use crate::codex_ops::tests::*;
    use crate::codex_ops::CODEX_OPS;
    use crate::daemon::Ops;

    use notchling_local_api::{topics, ErrorCode, Handler, OpSpec};
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn the_daemon_routes_the_codex_ops_and_offers_the_tools_topic() {
        use crate::acting_ops_tests::app;
        let s = setup("route", false);
        let codex = s.ops.clone();
        let daemon = Ops::new(Arc::new(std::sync::Mutex::new(json!([])))).with_codex(codex);
        assert!(daemon.topics().contains(&topics::TOOLS));
        assert_eq!(
            daemon.topic_tier(topics::TOOLS),
            notchling_local_api::Tier::Agent
        );
        for op in CODEX_OPS {
            assert_eq!(daemon.spec(op), Some(OpSpec::APP), "{op}");
            assert_eq!(
                code(daemon.call(&app(), op, &json!({}))),
                (ErrorCode::Forbidden, ACTING_OFF.to_string())
            );
        }
    }
}

mod cluster {
    use crate::cluster_asks::tests::probe_tests::*;
    use crate::cluster_asks::tests::table;
    use crate::cluster_asks::tests::{reason, rig, set_status, BOX};
    use crate::cluster_forward::{Forward, NodeForward};
    use crate::cluster_testkit::{pair, Opts};
    use crate::consent_testkit::app_caller;
    use crate::daemon::Ops;
    use notchling_cluster_net::MemNet;

    use notchling_local_api::{ops, Handler};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn a_cited_apply_on_a_client_runs_where_the_same_call_without_an_id_would() {
        let net = MemNet::new();
        let mut client = Opts::named("client");
        client.client = true;
        let (home, client) = pair(&net, Opts::named("home"), client);
        let forward = Arc::new(NodeForward::new(client.node.clone()));
        for (action, args, op, _) in table() {
            if action == "create" {
                continue;
            }
            let r = rig(&format!("client-{action}"));
            let record = Arc::new(Record(Mutex::new(Vec::new())));
            let ops = Ops::new(Arc::new(Mutex::new(json!([]))))
                .with_cluster_asks(r.asks.clone())
                .with_forward(forward.clone())
                .with_group(record.clone());
            let id = r.card(action, args);
            let applied = r.row(&id).change["apply"]["args"].clone();
            let mut cited = applied.clone();
            cited["consentId"] = json!(id);
            assert!(forward.forward(&app_caller(), op, &applied).is_none());
            assert!(forward.forward(&app_caller(), op, &cited).is_none());
            let plain = ops.call(&app_caller(), op, &applied).unwrap();
            let done = ops.call(&app_caller(), op, &cited).unwrap();
            assert_eq!(plain, done, "{action}");
            assert_eq!(
                *record.0.lock().unwrap(),
                vec![(op.to_string(), applied.clone()), (op.to_string(), applied)],
                "{action}: the op got the same args with and without the id"
            );
            assert_eq!(r.row(&id).state.as_str(), "applied", "{action}");
        }
        assert!(
            home.calls.calls.lock().unwrap().is_empty(),
            "the primary was handed nothing by the forward step"
        );
    }

    #[test]
    fn a_cited_id_is_rechecked_here_before_anything_is_forwarded_to_the_primary() {
        let r = rig("order");
        let spy = Arc::new(Spy(Mutex::new(Vec::new())));
        let ops = crate::daemon_wiring::Ops::new(Arc::new(Mutex::new(json!([]))))
            .with_cluster_asks(r.asks.clone())
            .with_forward(spy.clone());
        let plain = ops
            .call(&app_caller(), ops::CLUSTER_REMOVE, &json!({"node": BOX}))
            .unwrap();
        assert_eq!(plain["forwarded"], true, "the spy is on the path");
        spy.0.lock().unwrap().clear();

        let id = r.card("remove", json!({"node": "build"}));
        set_status(&r, |s| s["cluster"]["id"] = json!("c2"));
        let stale = ops
            .call(
                &app_caller(),
                ops::CLUSTER_REMOVE,
                &json!({"node": BOX, "consentId": id}),
            )
            .unwrap_err();
        assert_eq!(reason(&stale), "stale");
        let ghost = ops
            .call(
                &app_caller(),
                ops::CLUSTER_REMOVE,
                &json!({"node": BOX, "consentId": "ghost"}),
            )
            .unwrap_err();
        assert_eq!(reason(&ghost), "needs_consent");
        assert!(spy.0.lock().unwrap().is_empty(), "nothing was forwarded");
        assert_eq!(r.row(&id).state.as_str(), "withdrawn");
    }
}

mod checks {
    use crate::checks_asks::checks_asks_tests::*;
    use crate::cited::Cited;
    use crate::consent_testkit::app_caller;

    use crate::op_group::OpGroup;

    use notchling_local_api::{ops, Handler};
    use serde_json::{json, Value};
    use std::sync::Arc;

    #[test]
    fn setup_apply_without_a_consent_id_is_refused_and_changes_nothing() {
        let r = rig("setup-no-consent");
        let calls = hooked(&r);
        let id = r.setup_card();
        let row = r.consent.get_row(&id).unwrap();
        let inner = row.change["apply"]["args"].clone();
        let mut with_null = inner.clone();
        with_null["consentId"] = Value::Null;
        let cited: &dyn Cited = &*r.asks;
        assert!(cited.claims(ops::CHECKS_SETUP_APPLY, &inner));
        assert!(cited.claims(ops::CHECKS_SETUP_APPLY, &with_null));
        let sessions = Arc::new(std::sync::Mutex::new(json!([])));
        let wired = crate::daemon_wiring_checks::wire(
            crate::daemon_wiring::Ops::new(sessions),
            r.consent.clone(),
            r.checks.clone(),
        );
        for bad in [&inner, &with_null] {
            let err = wired
                .call(&app_caller(), ops::CHECKS_SETUP_APPLY, bad)
                .expect_err("wired");
            assert_eq!(reason(&err), "needs_consent");
            let direct = r
                .asks
                .call(&app_caller(), ops::CHECKS_SETUP_APPLY, bad)
                .expect_err("direct");
            assert_eq!(reason(&direct), "needs_consent");
        }
        let card = r.card();
        let mut wrong = inner;
        wrong["consentId"] = json!(card);
        let err = wired
            .call(&app_caller(), ops::CHECKS_SETUP_APPLY, &wrong)
            .expect_err("wrong card");
        assert_eq!(reason(&err), "needs_consent");
        assert_eq!(r.state()["state"], "not_approved");
        assert!(!r.gate_on());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(r.consent.get_row(&id).unwrap().state.as_str(), "waiting");
        assert_eq!(r.consent.get_row(&card).unwrap().state.as_str(), "waiting");
    }
}

mod verify {
    use crate::bots_verify::post::tests::*;
    use notchling_work::bots::verify::Outcome;
    use notchling_work::bots::verify_settings::Post;
    use notchling_work::bots::verify_trust::{Confidence, Trust};

    use serde_json::{json, Value};

    #[test]
    fn the_phone_edits_an_open_card_by_its_item_id_through_the_bridge() {
        use crate::bridge_work::WorkBridge;
        let p = post_rig("post-phone-edit", Post::Ask);
        let bridge = WorkBridge::new();
        let call = |args: Value| bridge.call("bots.verdictEdit", args);
        let none = call(json!({"itemId": "verify-post:x", "text": "Hi"})).unwrap_err();
        assert!(none.message.contains("not set up"), "{}", none.message);
        bridge.bind_poster(p.poster.clone());
        p.run(&verdict(
            50,
            Outcome::Fits,
            Trust::Collaborator,
            Confidence::High,
        ));
        let (item, _) = p.card(50);
        let missing =
            call(json!({"itemId": "verify-post:octo/hello#9:1", "text": "Hi"})).unwrap_err();
        assert!(
            missing.message.contains("no open card"),
            "{}",
            missing.message
        );
        assert!(call(json!({"itemId": item.id, "text": " "})).is_err());
        let done = call(json!({"itemId": item.id, "text": "Small and on goal"})).unwrap();
        assert_eq!(done, json!({"ok": true}));
        let row = p.r.stored(50).unwrap();
        let body = row.posting.card.unwrap().draft.body;
        assert!(body.starts_with("This fits the project's goals: Small and on goal."));
        let (again, _) = p.card(50);
        assert_eq!(again.id, item.id);
        let verdict = &again.open.unwrap()["verdict"];
        assert!(verdict["comment"]
            .as_str()
            .unwrap()
            .contains("Small and on goal"));
        assert_eq!(verdict["slot"], json!("Small and on goal"));
        assert_eq!(verdict["editable"], json!(true));
    }
}

mod identity {

    use crate::identity::agent_tests::*;

    #[test]
    fn a_notchling_agent_session_passes_the_checks_that_want_a_session() {
        let home = Home::new("ops");
        home.lease("800 5000\n");
        let who = identify(&home, Table::new(), true);
        let (session, organization) =
            crate::daemon_wiring_machines::machines_ops::caller_of(&who).unwrap();
        assert_eq!(session, format!("notchling:{SESSION}"));
        assert!(!organization.is_empty());
        assert!(crate::setup_cards::session_of(&who).is_ok());
    }

    #[test]
    fn a_session_name_in_the_environment_alone_names_no_session() {
        let home = Home::new("forged");
        std::env::set_var("NOTCHLING_AGENT_SESSION", SESSION);
        let who = identify(&home, Table::new(), true);
        std::env::remove_var("NOTCHLING_AGENT_SESSION");
        assert_unverified(&who);
        assert!(crate::daemon_wiring_machines::machines_ops::caller_of(&who).is_err());
    }
}

mod badges {
    use crate::bridge_bots::tests::*;

    #[test]
    fn a_bot_home_gives_its_sessions_a_badge() {
        let (_root, ops) = installed("badge");
        let work = crate::bridge_work::WorkBridge::new();
        assert!(work.bot_badges().is_empty());
        work.bind_personal(ops);
        let badges = work.bot_badges();
        assert_eq!(badges.len(), 1);
        assert!(badges[0].0.is_dir());
        assert_eq!(badges[0].1["name"], "assistant");
        assert_eq!(badges[0].1["paused"], false);
    }
}

mod commands {

    #[test]
    fn the_command_parses_to_the_bot_command() {
        assert_eq!(
            crate::cli::parse(["bot".to_string(), "list".to_string()]),
            Ok(crate::cli::Command::Run {
                name: "bot",
                args: vec!["list".to_string()]
            })
        );
    }

    #[test]
    fn the_commands_parse_to_their_variants() {
        assert_eq!(
            crate::cli::parse(["outputs".to_string()]),
            Ok(crate::cli::Command::Run {
                name: "outputs",
                args: vec![]
            })
        );
        assert_eq!(
            crate::cli::parse(["output".to_string(), "o-1".to_string()]),
            Ok(crate::cli::Command::Run {
                name: "output",
                args: vec!["o-1".to_string()]
            })
        );
    }

    #[test]
    fn the_command_parses_to_the_work_command() {
        assert_eq!(
            crate::cli::parse(["work".to_string(), "show".to_string(), "w-1".to_string()]),
            Ok(crate::cli::Command::Run {
                name: "work",
                args: vec!["show".to_string(), "w-1".to_string()]
            })
        );
    }
}

mod install {
    use crate::daemon::Ops;
    use crate::install_ops::*;
    use crate::install_ops_tests::*;
    use crate::switches::SwitchFlag;
    use crate::switches::{INSTALL, INSTALL_OFF};

    use notchling_local_api::{ops, Handler, OpSpec};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_daemon_routes_the_install_ops() {
        let dir = Dir::new("routes");
        let handler = Ops::new(Arc::new(Mutex::new(json!([])))).with_group(Arc::new(
            InstallOps::new(rig(&dir, None), SwitchFlag::off(INSTALL, INSTALL_OFF)),
        ));
        assert_eq!(handler.spec(ops::INSTALL_APPLY), Some(OpSpec::APP));
    }
}

mod notices {
    use crate::cluster_inbox_testkit::node;

    use notchling_engine::inbox::{self, ActionId};

    #[test]
    fn a_mirror_keeps_no_turn_on_on_a_notice() {
        let owner = node(9);
        let mut notice = crate::switch_asks::off_notice("acting", "claude", None, 1);
        notice.actions.push(inbox::Action {
            id: ActionId::Done,
            label: "Done".to_string(),
            primary: false,
        });
        let shown = crate::inbox_mirrors::display(&owner, notice).unwrap();
        assert_eq!(
            shown.actions.iter().map(|a| a.id).collect::<Vec<_>>(),
            vec![ActionId::Done]
        );
    }
}
