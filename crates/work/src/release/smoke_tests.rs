use super::smoke::{
    list, promotion, record, valid_machine, valid_version, Build, Outcome, Record, Refusal, KEEP,
};
use notchling_engine::sessions::testutil::TempDir;

fn rec(version: &str, result: Outcome, build: Build, at: u64) -> Record {
    Record {
        version: version.to_string(),
        result,
        machine: "m1".to_string(),
        build,
        project: None,
        beta: Some(1),
        job: None,
        at,
    }
}

#[test]
fn versions_and_machines_are_checked() {
    assert!(valid_version("2.1.0"));
    assert!(valid_version("10.0.12"));
    for bad in [
        "2.1",
        "2.1.0.1",
        "v2.1.0",
        "2.01.0",
        "2.1.x",
        "",
        "2.1.0-beta.1",
    ] {
        assert!(!valid_version(bad), "{bad}");
    }
    assert!(valid_machine("m1"));
    assert!(!valid_machine(""));
    assert!(!valid_machine("m 1"));
    assert!(!valid_machine("a/b"));
}

#[test]
fn a_record_is_kept_and_listed_newest_first() {
    let dir = TempDir::new("smoke-list");
    record(&dir.path("d"), rec("2.1.0", Outcome::Fail, Build::Beta, 1)).unwrap();
    record(&dir.path("d"), rec("2.1.0", Outcome::Pass, Build::Beta, 2)).unwrap();
    record(&dir.path("d"), rec("2.2.0", Outcome::Pass, Build::Main, 3)).unwrap();
    let all = list(&dir.path("d"), None).unwrap();
    assert_eq!(all.iter().map(|r| r.at).collect::<Vec<_>>(), [3, 2, 1]);
    let one = list(&dir.path("d"), Some("2.1.0")).unwrap();
    assert_eq!(one.len(), 2);
    assert_eq!(one[0].result, Outcome::Pass);
}

#[test]
fn a_bad_version_or_machine_is_refused_and_nothing_is_kept() {
    let dir = TempDir::new("smoke-bad");
    let mut bad = rec("2.1", Outcome::Pass, Build::Beta, 1);
    assert!(record(&dir.path("d"), bad.clone()).is_err());
    bad.version = "2.1.0".to_string();
    bad.machine = "m 1".to_string();
    assert!(record(&dir.path("d"), bad).is_err());
    assert!(list(&dir.path("d"), None).unwrap().is_empty());
}

#[test]
fn only_the_newest_records_are_kept() {
    let dir = TempDir::new("smoke-keep");
    for at in 0..(KEEP as u64 + 5) {
        record(&dir.path("d"), rec("2.1.0", Outcome::Pass, Build::Beta, at)).unwrap();
    }
    let all = list(&dir.path("d"), None).unwrap();
    assert_eq!(all.len(), KEEP);
    assert_eq!(all[0].at, KEEP as u64 + 4);
}

#[test]
fn promotion_needs_a_passing_smoke_record_on_the_beta_build() {
    let dir = TempDir::new("smoke-promote");
    assert_eq!(
        promotion(&dir.path("d"), "2.1.0", 1),
        Err(Refusal::NoRecord)
    );
    record(&dir.path("d"), rec("2.1.0", Outcome::Pass, Build::Main, 1)).unwrap();
    assert_eq!(
        promotion(&dir.path("d"), "2.1.0", 1),
        Err(Refusal::NoRecord),
        "a pass on the main build is not a pass on the Beta build"
    );
    record(&dir.path("d"), rec("2.1.0", Outcome::Pass, Build::Beta, 2)).unwrap();
    assert_eq!(promotion(&dir.path("d"), "2.1.0", 1).unwrap().at, 2);
    assert_eq!(
        promotion(&dir.path("d"), "2.2.0", 1),
        Err(Refusal::NoRecord)
    );
}

#[test]
fn a_later_failure_cancels_an_earlier_pass() {
    let dir = TempDir::new("smoke-later-fail");
    record(&dir.path("d"), rec("2.1.0", Outcome::Pass, Build::Beta, 1)).unwrap();
    record(&dir.path("d"), rec("2.1.0", Outcome::Fail, Build::Beta, 2)).unwrap();
    assert_eq!(
        promotion(&dir.path("d"), "2.1.0", 1),
        Err(Refusal::Failed("m1".to_string()))
    );
}

#[test]
fn a_pass_on_one_beta_does_not_promote_another() {
    let dir = TempDir::new("smoke-beta-number");
    record(&dir.path("d"), rec("2.1.0", Outcome::Pass, Build::Beta, 1)).unwrap();
    assert!(promotion(&dir.path("d"), "2.1.0", 1).is_ok());
    assert_eq!(
        promotion(&dir.path("d"), "2.1.0", 2),
        Err(Refusal::NoRecord)
    );
    let mut unknown = rec("2.1.0", Outcome::Pass, Build::Beta, 2);
    unknown.beta = None;
    record(&dir.path("d"), unknown).unwrap();
    assert_eq!(
        promotion(&dir.path("d"), "2.1.0", 2),
        Err(Refusal::NoRecord)
    );
}
