use super::config::Config;
use super::from_checks::*;
use crate::checks::approvals::Approval;
use crate::checks::config::{load_from, Loaded};
use crate::checks::files::Probe;

const FOLDER: &str = "/work/app";

const SETS: &str = r#""sets":{"fast":{"steps":[{"id":"t","run":["cargo","test"]}]},
    "full":{"extends":"fast","steps":[{"id":"c","run":["cargo","clippy"]}]}}"#;

fn checks(text: &str) -> Loaded {
    load_from(Some(text.as_bytes().to_vec()), &|_| Probe::Missing)
}

fn with(ci: &str) -> Loaded {
    checks(&format!(r#"{{"version":1,{SETS},"ci":{ci}}}"#))
}

fn with_ci() -> Loaded {
    with(
        r#"{"pr":{"fast":["guard","rust-affected"]},"train":{"full":["rust-test","rust-clippy"]}}"#,
    )
}

fn hash_of(loaded: &Loaded, set: &str) -> String {
    loaded
        .sets
        .iter()
        .find_map(|s| match s {
            Ok((resolved, hash)) if resolved.name == set => Some(hash.clone()),
            _ => None,
        })
        .unwrap()
}

fn approve(loaded: &Loaded, project: &str, sets: &[&str]) -> Vec<Approval> {
    sets.iter()
        .map(|set| Approval {
            project: project.to_string(),
            set: set.to_string(),
            hash: hash_of(loaded, set),
            by: "maintainer".to_string(),
            at: "2026-12-17".to_string(),
            from: None,
        })
        .collect()
}

fn inputs<'a>(loaded: &'a Loaded, approvals: &'a [Approval]) -> Inputs<'a> {
    Inputs {
        folder: Some(FOLDER),
        missing: None,
        checks: Some(loaded),
        approvals,
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn approved_sets_give_required_checks() {
    let loaded = with_ci();
    let approvals = approve(&loaded, FOLDER, &["fast", "full"]);
    let resolved = resolve(&inputs(&loaded, &approvals));
    assert_eq!(resolved.pr, Some(names(&["guard", "rust-affected"])));
    assert_eq!(resolved.train, Some(names(&["rust-test", "rust-clippy"])));
    assert_eq!(resolved.sources.checks_pr.from, Place::Checks);
    assert_eq!(resolved.sources.checks_pr.sets, names(&["fast"]));
}

#[test]
fn checks_only_add_to_the_delivery_file() {
    let loaded = with_ci();
    let approvals = approve(&loaded, FOLDER, &["fast", "full"]);
    let mut resolved = resolve(&inputs(&loaded, &approvals));
    let mut config = Config::defaults();
    config.checks.pr = names(&["guard", "rust-test"]);
    config.checks.train = names(&["phone-test"]);
    apply(&mut config, &mut resolved);
    assert_eq!(
        config.checks.pr,
        names(&["guard", "rust-test", "rust-affected"])
    );
    assert_eq!(
        config.checks.train,
        names(&["phone-test", "rust-test", "rust-clippy"])
    );
    assert_eq!(resolved.sources.checks_pr.added, names(&["rust-affected"]));
    assert_eq!(
        resolved.sources.checks_train.added,
        names(&["rust-test", "rust-clippy"])
    );
}

#[test]
fn a_fallback_leaves_the_delivery_file_alone() {
    let loaded = with_ci();
    let approvals = approve(&loaded, FOLDER, &["fast"]);
    let mut resolved = resolve(&inputs(&loaded, &approvals));
    let mut config = Config::defaults();
    config.checks.train = names(&["kept"]);
    apply(&mut config, &mut resolved);
    assert_eq!(config.checks.train, names(&["kept"]));
    assert_eq!(config.checks.pr, names(&["guard", "rust-affected"]));
    assert_eq!(resolved.sources.checks_train.from, Place::Delivery);
    assert_eq!(resolved.sources.checks_train.why, Some(Why::NotApproved));
    assert_eq!(resolved.sources.checks_train.set.as_deref(), Some("full"));
}

#[test]
fn a_changed_set_falls_back_for_its_role_only() {
    let loaded = with_ci();
    let mut approvals = approve(&loaded, FOLDER, &["fast", "full"]);
    approvals[0].hash = "old".to_string();
    let resolved = resolve(&inputs(&loaded, &approvals));
    assert_eq!(resolved.pr, None);
    assert_eq!(resolved.sources.checks_pr.why, Some(Why::Changed));
    assert!(resolved.train.is_some());
}

#[test]
fn changing_ci_names_changes_the_hash() {
    let before = with_ci();
    let after = with(r#"{"pr":{"fast":["guard"]},"train":{"full":["rust-test","rust-clippy"]}}"#);
    assert_ne!(hash_of(&before, "fast"), hash_of(&after, "fast"));
    assert_eq!(hash_of(&before, "full"), hash_of(&after, "full"));
    let approvals = approve(&before, FOLDER, &["fast", "full"]);
    let resolved = resolve(&inputs(&after, &approvals));
    assert_eq!(resolved.sources.checks_pr.why, Some(Why::Changed));
}

#[test]
fn a_set_without_ci_keeps_its_old_hash() {
    let plain = checks(&format!(r#"{{"version":1,{SETS}}}"#));
    let mapped = with(r#"{"train":{"full":["rust-clippy"]}}"#);
    assert_eq!(hash_of(&plain, "fast"), hash_of(&mapped, "fast"));
}

#[test]
fn a_bad_ci_block_only_turns_the_overlay_off() {
    for bad in [
        r#"{"pr":{"gone":["a"]}}"#,
        r#"{"pr":{"fast":["a;b"]}}"#,
        r#"{"pr":{"fast":["a"],"full":["a"]}}"#,
    ] {
        let loaded = with(bad);
        assert!(loaded.error.is_none(), "{bad}");
        assert!(loaded.sets.iter().all(Result::is_ok), "{bad}");
        let file = loaded.file.as_ref().unwrap();
        assert!(file.ci_error.is_some(), "{bad}");
        let approvals = approve(&loaded, FOLDER, &["fast", "full"]);
        let resolved = resolve(&inputs(&loaded, &approvals));
        assert_eq!(resolved.sources.checks_pr.why, Some(Why::CiBroken));
        assert!(resolved.sources.checks_pr.problem.is_some());
        assert_eq!(resolved.pr, None);
    }
}

#[test]
fn an_empty_list_counts_as_no_ci() {
    let loaded = with(r#"{"pr":{"fast":[]}}"#);
    let approvals = approve(&loaded, FOLDER, &["fast", "full"]);
    let resolved = resolve(&inputs(&loaded, &approvals));
    assert_eq!(resolved.pr, None);
    assert_eq!(resolved.sources.checks_pr.why, Some(Why::NoCi));
}

#[test]
fn every_missing_piece_falls_back_with_a_reason() {
    let bare = resolve(&Inputs {
        folder: None,
        missing: Some(Why::NoMainCheckout),
        checks: None,
        approvals: &[],
    });
    assert_eq!(bare.sources.checks_pr.why, Some(Why::NoMainCheckout));
    assert_eq!(none().sources.checks_pr.why, Some(Why::NoFolder));
    let missing = load_from(None, &|_| Probe::Missing);
    let r = resolve(&inputs(&missing, &[]));
    assert_eq!(r.sources.checks_pr.why, Some(Why::NoChecksFile));
    let broken = checks("{not json");
    let r = resolve(&inputs(&broken, &[]));
    assert_eq!(r.sources.checks_train.why, Some(Why::ChecksBroken));
    let no_ci = checks(r#"{"version":1,"sets":{"fast":{"steps":[]}}}"#);
    let r = resolve(&inputs(&no_ci, &[]));
    assert_eq!(r.sources.checks_pr.why, Some(Why::NoCi));
}

#[test]
fn a_broken_set_falls_back() {
    let loaded = checks(
        r#"{"version":1,"sets":{"fast":{"steps":[{"id":"t","run":["cargo","test"]},{"id":"t","run":["cargo","fmt"]}]}},
            "ci":{"pr":{"fast":["guard"]}}}"#,
    );
    let resolved = resolve(&inputs(&loaded, &[]));
    assert_eq!(resolved.sources.checks_pr.why, Some(Why::SetBroken));
    assert_eq!(resolved.sources.checks_pr.set.as_deref(), Some("fast"));
}

#[test]
fn approvals_match_windows_folder_spellings() {
    let loaded = with_ci();
    let approvals = approve(&loaded, r"\\?\C:\Work\App\", &["fast", "full"]);
    let resolved = resolve(&Inputs {
        folder: Some("c:/work/app"),
        missing: None,
        checks: Some(&loaded),
        approvals: &approvals,
    });
    assert_eq!(resolved.sources.checks_pr.from, Place::Checks);
    let other = approve(&loaded, "/work/app-other", &["fast", "full"]);
    let resolved = resolve(&inputs(&loaded, &other));
    assert_eq!(resolved.sources.checks_pr.why, Some(Why::NotApproved));
}

#[test]
fn folder_keys_are_canonical() {
    assert_eq!(folder_key(r"C:\Work\App\"), "c:/work/app");
    assert_eq!(folder_key(r"\\?\C:\Work\App"), "c:/work/app");
    assert_eq!(
        folder_key(r"\\?\UNC\server\share\app"),
        "//server/share/app"
    );
    assert_eq!(folder_key("/work/app///"), "/work/app");
    assert_eq!(folder_key("/"), "/");
    assert_eq!(folder_key("C:/"), "c:/");
    assert!(!same_folder("", ""));
    assert!(same_folder("/work/app/", "/work/app"));
}

#[test]
fn sources_serialize_plainly() {
    let loaded = with_ci();
    let approvals = approve(&loaded, FOLDER, &["fast"]);
    let mut resolved = resolve(&inputs(&loaded, &approvals));
    let mut config = Config::defaults();
    apply(&mut config, &mut resolved);
    let value = serde_json::to_value(&resolved.sources).unwrap();
    assert_eq!(value["checksPr"]["from"], "checks");
    assert_eq!(value["checksPr"]["sets"][0], "fast");
    assert_eq!(value["checksPr"]["added"][1], "rust-affected");
    assert_eq!(value["checksTrain"]["from"], "delivery");
    assert_eq!(value["checksTrain"]["why"], "not_approved");
    assert!(value.get("flaky").is_none());
    assert!(value.get("bugRepro").is_none());
}
