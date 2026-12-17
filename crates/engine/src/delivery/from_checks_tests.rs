use super::config::Config;
use super::from_checks::*;
use crate::checks::approvals::Approval;
use crate::checks::config::{load_from, Loaded};
use crate::checks::files::Probe;
use crate::checks::ledger::{Example, Hit, Kind, Row, Source, State};

const FOLDER: &str = "/work/app";
const REPO: &str = "owner/app";

fn checks(text: &str) -> Loaded {
    load_from(Some(text.as_bytes().to_vec()), &|_| Probe::Missing)
}

fn with_ci() -> Loaded {
    checks(
        r#"{"version":1,
            "sets":{"fast":{"steps":[{"id":"t","run":["cargo","test"]}]},
                    "full":{"extends":"fast","steps":[{"id":"c","run":["cargo","clippy"]}]}},
            "ci":{"pr":{"fast":["guard","rust-affected"]},
                  "train":{"full":["rust-test","rust-clippy"]},
                  "repro":{"fast":"repro"}}}"#,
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
        })
        .collect()
}

fn inputs<'a>(loaded: &'a Loaded, approvals: &'a [Approval], ledger: &'a [Row]) -> Inputs<'a> {
    Inputs {
        repo: REPO,
        folder: Some(FOLDER),
        checks: Some(loaded),
        approvals,
        ledger,
    }
}

fn row(project: &str, fingerprint: &str, kind: Kind, state: State, source: Source) -> Row {
    Row {
        project: project.to_string(),
        fingerprint: fingerprint.to_string(),
        kind,
        coded: true,
        hits: vec![Hit {
            at_ms: 1,
            session: "pr-1".to_string(),
            source,
            example: Example::default(),
        }],
        state,
        card: None,
        rule: None,
        declined_ms: None,
        builder: None,
        proposed_ms: None,
    }
}

#[test]
fn approved_sets_give_the_required_checks() {
    let loaded = with_ci();
    let approvals = approve(&loaded, FOLDER, &["fast", "full"]);
    let resolved = resolve(&inputs(&loaded, &approvals, &[]));
    assert_eq!(
        resolved.pr,
        Some(vec!["guard".to_string(), "rust-affected".to_string()])
    );
    assert_eq!(
        resolved.train,
        Some(vec!["rust-test".to_string(), "rust-clippy".to_string()])
    );
    assert_eq!(resolved.repro, Some("repro".to_string()));
    assert_eq!(resolved.sources.checks_pr.from, Place::Checks);
    assert_eq!(resolved.sources.checks_pr.sets, vec!["fast".to_string()]);
    assert_eq!(resolved.sources.checks_train.sets, vec!["full".to_string()]);
}

#[test]
fn apply_overrides_only_what_checks_gave() {
    let loaded = with_ci();
    let approvals = approve(&loaded, FOLDER, &["fast"]);
    let resolved = resolve(&inputs(&loaded, &approvals, &[]));
    let mut config = Config::defaults();
    config.checks.train = vec!["kept".to_string()];
    apply(&mut config, &resolved);
    assert_eq!(config.checks.pr, vec!["guard", "rust-affected"]);
    assert_eq!(config.checks.train, vec!["kept"]);
    assert_eq!(config.bug_repro.check, "repro");
    assert_eq!(resolved.sources.checks_train.from, Place::Delivery);
    assert_eq!(resolved.sources.checks_train.why, Some(Why::NotApproved));
    assert_eq!(resolved.sources.checks_train.set.as_deref(), Some("full"));
}

#[test]
fn a_changed_set_falls_back() {
    let loaded = with_ci();
    let mut approvals = approve(&loaded, FOLDER, &["fast", "full"]);
    approvals[0].hash = "old".to_string();
    let resolved = resolve(&inputs(&loaded, &approvals, &[]));
    assert_eq!(resolved.pr, None);
    assert_eq!(resolved.sources.checks_pr.why, Some(Why::Changed));
    assert_eq!(resolved.repro, None);
    assert!(resolved.train.is_some());
}

#[test]
fn changing_ci_names_changes_the_hash() {
    let before = with_ci();
    let after = checks(
        r#"{"version":1,
            "sets":{"fast":{"steps":[{"id":"t","run":["cargo","test"]}]},
                    "full":{"extends":"fast","steps":[{"id":"c","run":["cargo","clippy"]}]}},
            "ci":{"pr":{"fast":["guard"]},
                  "train":{"full":["rust-test","rust-clippy"]},
                  "repro":{"fast":"repro"}}}"#,
    );
    assert_ne!(hash_of(&before, "fast"), hash_of(&after, "fast"));
    assert_eq!(hash_of(&before, "full"), hash_of(&after, "full"));
    let approvals = approve(&before, FOLDER, &["fast", "full"]);
    let resolved = resolve(&inputs(&after, &approvals, &[]));
    assert_eq!(resolved.pr, None);
    assert_eq!(resolved.sources.checks_pr.why, Some(Why::Changed));
}

#[test]
fn a_set_without_ci_keeps_its_old_hash() {
    let plain =
        checks(r#"{"version":1,"sets":{"fast":{"steps":[{"id":"t","run":["cargo","test"]}]}}}"#);
    let mapped = checks(
        r#"{"version":1,"sets":{"fast":{"steps":[{"id":"t","run":["cargo","test"]}]},
            "full":{"steps":[{"id":"c","run":["cargo","clippy"]}]}},
            "ci":{"train":{"full":["rust-clippy"]}}}"#,
    );
    assert_eq!(hash_of(&plain, "fast"), hash_of(&mapped, "fast"));
}

#[test]
fn every_missing_piece_falls_back_with_a_reason() {
    let bare = resolve(&Inputs {
        repo: REPO,
        folder: None,
        checks: None,
        approvals: &[],
        ledger: &[],
    });
    assert_eq!(bare.sources.checks_pr.why, Some(Why::NoFolder));
    assert_eq!(bare.sources.flaky.why, Some(Why::NoFlaky));
    let missing = load_from(None, &|_| Probe::Missing);
    let r = resolve(&inputs(&missing, &[], &[]));
    assert_eq!(r.sources.checks_pr.why, Some(Why::NoChecksFile));
    let broken = checks("{not json");
    let r = resolve(&inputs(&broken, &[], &[]));
    assert_eq!(r.sources.checks_train.why, Some(Why::ChecksBroken));
    let no_ci = checks(r#"{"version":1,"sets":{"fast":{"steps":[]}}}"#);
    let r = resolve(&inputs(&no_ci, &[], &[]));
    assert_eq!(r.sources.bug_repro.why, Some(Why::NoCi));
    let unknown_set = checks(r#"{"version":1,"sets":{"fast":{}},"ci":{"pr":{"gone":["a"]}}}"#);
    assert!(unknown_set.error.is_some());
    assert_eq!(bare.sources, none().sources);
}

#[test]
fn a_broken_set_falls_back() {
    let loaded = checks(
        r#"{"version":1,"sets":{"fast":{"steps":[{"id":"t","run":["cargo","test"]},{"id":"t","run":["cargo","fmt"]}]}},
            "ci":{"pr":{"fast":["guard"]}}}"#,
    );
    let resolved = resolve(&inputs(&loaded, &[], &[]));
    assert_eq!(resolved.sources.checks_pr.why, Some(Why::SetBroken));
    assert_eq!(resolved.sources.checks_pr.set.as_deref(), Some("fast"));
}

#[test]
fn approvals_match_windows_folder_spellings() {
    let loaded = with_ci();
    let approvals = approve(&loaded, r"\\?\C:\Work\App\", &["fast", "full"]);
    let resolved = resolve(&Inputs {
        repo: REPO,
        folder: Some("c:/work/app"),
        checks: Some(&loaded),
        approvals: &approvals,
        ledger: &[],
    });
    assert_eq!(resolved.sources.checks_pr.from, Place::Checks);
    let other = approve(&loaded, "/work/app-other", &["fast", "full"]);
    let resolved = resolve(&inputs(&loaded, &other, &[]));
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
    assert!(!same_folder("/work/App", "/work/app"));
}

#[test]
fn flaky_comes_from_accepted_ci_test_rows() {
    let loaded = with_ci();
    let ledger = vec![
        row(
            REPO,
            "cargo-test:slow_one",
            Kind::Test,
            State::Accepted,
            Source::Ci,
        ),
        row(
            FOLDER,
            "go-test:TestRace",
            Kind::Test,
            State::Accepted,
            Source::Ci,
        ),
        row(
            REPO,
            "cargo-test:seen_only",
            Kind::Test,
            State::Seen,
            Source::Ci,
        ),
        row(
            REPO,
            "cargo-test:gate_only",
            Kind::Test,
            State::Accepted,
            Source::Gate,
        ),
        row(REPO, "clippy:x", Kind::Lint, State::Accepted, Source::Ci),
        row(
            "other/repo",
            "cargo-test:theirs",
            Kind::Test,
            State::Accepted,
            Source::Ci,
        ),
    ];
    let resolved = resolve(&inputs(&loaded, &[], &ledger));
    let flaky = resolved.flaky.unwrap();
    let tests: Vec<&str> = flaky.iter().map(|f| f.test.as_str()).collect();
    assert_eq!(tests, vec!["slow_one", "TestRace"]);
    assert_eq!(flaky[0].tool, "cargo-test");
    assert_eq!(resolved.sources.flaky.from, Place::Ledger);
    assert_eq!(resolved.sources.flaky.count, Some(2));
}

#[test]
fn sources_serialize_plainly() {
    let loaded = with_ci();
    let approvals = approve(&loaded, FOLDER, &["fast"]);
    let resolved = resolve(&inputs(&loaded, &approvals, &[]));
    let value = serde_json::to_value(&resolved.sources).unwrap();
    assert_eq!(value["checksPr"]["from"], "checks");
    assert_eq!(value["checksPr"]["sets"][0], "fast");
    assert_eq!(value["checksTrain"]["from"], "delivery");
    assert_eq!(value["checksTrain"]["why"], "not_approved");
    assert_eq!(value["checksTrain"]["set"], "full");
    assert_eq!(value["flaky"]["why"], "no_flaky");
}
