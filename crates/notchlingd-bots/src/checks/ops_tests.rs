use super::*;
use notchling_local_api::{ClientKind, ErrorCode, Tier};

fn agent() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: None,
    }
}

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../work/tests/fixtures/checks")
        .join(name)
        .join("repo")
        .canonicalize()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

fn ops_at(ms: i64) -> Arc<ChecksOps> {
    ChecksOps::new(Arc::new(move || ms))
}

#[test]
fn both_ops_are_agent_reads() {
    let checks = ops_at(0);
    for op in [ops::CHECKS_SCAN, ops::CHECKS_SCORECARD] {
        let spec = checks.spec(op).map(|s| (s.tier, s.acts));
        assert_eq!(spec, Some((Tier::Agent, false)), "{op}");
    }
    assert!(checks.spec("checks.gate.unknown").is_none());
}

#[test]
fn scan_returns_and_keeps_the_scorecard() {
    let checks = ops_at(1_765_270_800_000);
    let path = fixture("rust");
    let reply = checks
        .call(&agent(), ops::CHECKS_SCAN, &json!({"path": path}))
        .unwrap_or_default();
    assert_eq!(reply["scorecard"]["project"], json!(path));
    assert_eq!(reply["scorecard"]["stacks"], json!(["rust"]));
    assert_eq!(reply["scorecard"]["layers"][0]["id"], json!("L1-shape"));
    assert!(reply["scorecard"]["scannedAt"]
        .as_str()
        .is_some_and(|t| t.starts_with("2025-12-09")));
    let all = checks
        .call(&agent(), ops::CHECKS_SCORECARD, &json!({}))
        .unwrap_or_default();
    assert_eq!(all["scorecards"].as_array().map(Vec::len), Some(1));
    assert_eq!(all["scorecards"][0], reply["scorecard"]);
}

#[test]
fn scorecard_scans_a_project_it_has_not_seen() {
    let checks = ops_at(0);
    let reply = checks
        .call(
            &agent(),
            ops::CHECKS_SCORECARD,
            &json!({"path": fixture("go")}),
        )
        .unwrap_or_default();
    assert_eq!(reply["scorecards"][0]["stacks"], json!(["go"]));
}

#[test]
fn a_relative_or_missing_path_is_refused() {
    let checks = ops_at(0);
    for args in [
        json!({}),
        json!({"path": "relative/dir"}),
        json!({"path": "/no/such/folder/for/checks"}),
        json!({"path": 3}),
    ] {
        let code = checks
            .call(&agent(), ops::CHECKS_SCAN, &args)
            .err()
            .map(|e| e.code);
        assert_eq!(code, Some(ErrorCode::BadRequest), "{args}");
    }
}

#[test]
fn the_same_folder_scans_the_same_way_twice() {
    let checks = ops_at(5);
    let args = json!({"path": fixture("monorepo")});
    let a = checks
        .call(&agent(), ops::CHECKS_SCAN, &args)
        .unwrap_or_default();
    let b = checks
        .call(&agent(), ops::CHECKS_SCAN, &args)
        .unwrap_or_default();
    assert_eq!(a, b);
}

#[test]
fn saved_scorecards_survive_a_restart() {
    let tmp = crate::limits_ops_tests::TempDir::new("checks-ops-saved-cards");
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).unwrap();
    let path = fixture("rust");
    let first = ChecksOps::with_data(Arc::new(|| 0), Some(&data), None);
    first
        .call(&agent(), ops::CHECKS_SCAN, &json!({"path": path}))
        .expect("scan");
    assert!(data.join(SCORECARDS_FILE).is_file());
    drop(first);
    let again = ChecksOps::with_data(Arc::new(|| 0), Some(&data), None);
    let all = again
        .call(&agent(), ops::CHECKS_SCORECARD, &json!({}))
        .expect("all");
    assert_eq!(all["scorecards"].as_array().map(Vec::len), Some(1));
    assert_eq!(all["scorecards"][0]["project"], json!(path));
}

#[test]
fn a_project_with_a_gate_setting_is_scanned_on_its_own() {
    let tmp = crate::limits_ops_tests::TempDir::new("checks-ops-known-cards");
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).unwrap();
    let path = fixture("go");
    let checks = ChecksOps::with_data(Arc::new(|| 0), Some(&data), None);
    let settings = checks.gate.settings.as_ref().unwrap();
    let gate = notchling_work::checks::gate::ProjectGate {
        on: true,
        ..settings.get(&path)
    };
    settings.put(&path, gate).unwrap();
    let all = checks
        .call(&agent(), ops::CHECKS_SCORECARD, &json!({}))
        .expect("all");
    assert_eq!(all["scorecards"][0]["project"], json!(path));
    assert_eq!(all["scorecards"][0]["stacks"], json!(["go"]));
}

#[test]
fn a_project_with_only_an_approved_set_is_scanned_on_its_own() {
    let tmp = crate::limits_ops_tests::TempDir::new("checks-ops-approved-cards");
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).unwrap();
    let path = fixture("go");
    let checks = ChecksOps::with_data(Arc::new(|| 0), Some(&data), None);
    let approvals = checks.sets.approvals_ref().expect("approvals");
    approvals
        .put(notchling_work::checks::approvals::Approval {
            project: path.clone(),
            set: "fast".to_string(),
            hash: "0".repeat(64),
            by: "user".to_string(),
            at: "2026-12-18T00:00:00Z".to_string(),
            from: None,
        })
        .unwrap();
    let all = checks
        .call(&agent(), ops::CHECKS_SCORECARD, &json!({}))
        .expect("all");
    assert_eq!(all["scorecards"].as_array().map(Vec::len), Some(1));
    assert_eq!(all["scorecards"][0]["project"], json!(path));
    assert_eq!(all["scorecards"][0]["stacks"], json!(["go"]));
}

#[test]
fn one_call_scans_only_one_of_the_older_cards_again() {
    let checks = ops_at(0);
    for name in ["go", "rust"] {
        let args = json!({"path": fixture(name)});
        checks
            .call(&agent(), ops::CHECKS_SCAN, &args)
            .expect("a card");
    }
    for card in checks.kept.lock().unwrap().values_mut() {
        card.detector_version = DETECTOR_VERSION - 1;
    }
    for newer in [1, 2, 2] {
        let reply = checks.call(&agent(), ops::CHECKS_SCORECARD, &json!({}));
        let reply = reply.expect("cards");
        let cards = reply["scorecards"].as_array().expect("a list");
        let now = |card: &&Value| card["detectorVersion"] == json!(DETECTOR_VERSION);
        assert_eq!((cards.len(), cards.iter().filter(now).count()), (2, newer));
    }
}

#[test]
fn an_older_card_that_stays_old_does_not_hold_up_the_others() {
    let older = ["a", "b", "c"].map(PathBuf::from);
    let mut last = None;
    for want in ["a", "b", "c", "a"] {
        last = next_older(&older, last.as_ref()).cloned();
        assert_eq!(last, Some(PathBuf::from(want)));
    }
    let rest = &older[2..];
    assert_eq!(next_older(rest, last.as_ref()), rest.first());
    assert_eq!(next_older(&[], last.as_ref()), None);
}

#[test]
fn an_old_card_that_found_no_stack_is_scanned_again() {
    let checks = ops_at(0);
    let path = fixture("c");
    checks
        .call(&agent(), ops::CHECKS_SCAN, &json!({"path": path}))
        .unwrap_or_default();
    for args in [json!({"path": path}), json!({})] {
        for card in checks
            .kept
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values_mut()
        {
            card.detector_version = 1;
            card.stacks.clear();
        }
        let reply = checks
            .call(&agent(), ops::CHECKS_SCORECARD, &args)
            .unwrap_or_default();
        assert_eq!(reply["scorecards"][0]["stacks"], json!(["c"]), "{args}");
    }
}

#[test]
fn a_card_of_older_rules_is_scanned_again_and_one_of_these_rules_is_kept() {
    let checks = ops_at(0);
    let path = fixture("rust");
    let scanned = checks
        .call(&agent(), ops::CHECKS_SCAN, &json!({"path": path}))
        .expect("a card");
    let layers = &scanned["scorecard"]["layers"];
    assert!(layers.as_array().is_some_and(|layers| !layers.is_empty()));
    for version in [DETECTOR_VERSION - 1, DETECTOR_VERSION] {
        for args in [json!({"path": path}), json!({})] {
            for card in checks.kept.lock().unwrap().values_mut() {
                card.detector_version = version;
                card.layers.clear();
            }
            let reply = checks.call(&agent(), ops::CHECKS_SCORECARD, &args);
            let shown = reply.expect("cards")["scorecards"][0]["layers"].clone();
            let again = version < DETECTOR_VERSION;
            assert_eq!(shown == *layers, again, "{version} {args}");
        }
    }
}
