use super::*;
use crate::checks::ledger::{Ledger, Source};
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::test_support::scratch;

fn stalled() -> Outcome {
    let mut o = Outcome::new(Tool::Codex);
    o.model = Some("gpt-6".into());
    o.account = Some("first".into());
    notchling_engine::delegate::watchdog::mark(&mut o, std::time::Duration::from_secs(600));
    o
}

#[test]
fn each_stalled_expired_or_checks_failed_job_names_its_kind() {
    assert_eq!(what_of(&stalled()), Some(STALLED));
    let mut expired = Outcome::new(Tool::Agy);
    expired.timed_out = true;
    assert_eq!(what_of(&expired), Some(EXPIRED));
    let mut checks = Outcome::new(Tool::Claude);
    checks.code = Some(CHECKS_FAILED.into());
    assert_eq!(what_of(&checks), Some(CHECKS_FAILED));
    assert_eq!(what_of(&Outcome::new(Tool::Codex)), None);
    let mut other = Outcome::new(Tool::Codex);
    other.error = Some("boom".into());
    assert_eq!(what_of(&other), None);
}

#[test]
fn a_stalled_job_adds_an_entry_with_what_tool_model_account_folder_and_why() {
    let data = scratch("mistakes");
    let folder = data.join("work");
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.to_string_lossy().into_owned();
    assert!(note(&data, &stalled(), &folder, "job-1", 1_000));
    let rows = Ledger::new(&data).rows(None);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.fingerprint, "delegate:stalled:codex");
    assert_eq!(row.project, folder);
    assert_eq!(row.hits.len(), 1);
    let hit = &row.hits[0];
    assert_eq!(hit.source, Source::Delegate);
    assert_eq!(hit.session, "job-1");
    assert_eq!(hit.example.file.as_deref(), Some(folder.as_str()));
    assert_eq!(
        hit.example.run.as_deref(),
        Some(
            notchling_locale::delegate::mistake_example(
                "stalled",
                "codex",
                "gpt-6",
                "first",
                &notchling_locale::delegate::stalled("10"),
            )
            .as_str()
        )
    );
}

#[test]
fn a_repeat_counts_toward_a_rule_the_way_the_log_does() {
    let data = scratch("mistakes-repeat");
    let folder = data.to_string_lossy().into_owned();
    for (n, job) in ["a", "b", "c"].iter().enumerate() {
        assert!(note(&data, &stalled(), &folder, job, 1_000 + n as i64));
    }
    let ledger = Ledger::new(&data);
    let row = ledger.get(&folder, "delegate:stalled:codex").unwrap();
    assert_eq!(row.hits.len(), 3);
    assert!(row.due(2_000));
    let raised = ledger.sweep(2_000).unwrap();
    assert_eq!(raised.len(), 1);
}

#[test]
fn time_limit_kills_are_logged_but_never_count_toward_a_rule() {
    let data = scratch("mistakes-expired");
    let folder = data.to_string_lossy().into_owned();
    let mut expired = Outcome::new(Tool::Agy);
    expired.timed_out = true;
    for (n, job) in ["a", "b", "c", "d"].iter().enumerate() {
        assert!(note(&data, &expired, &folder, job, 1_000 + n as i64));
    }
    let ledger = Ledger::new(&data);
    let row = ledger.get(&folder, "delegate:expired:agy").unwrap();
    assert_eq!(row.hits.len(), 4);
    assert!(!row.due(2_000));
    assert!(ledger.sweep(2_000).unwrap().is_empty());
    let alarm = ledger
        .rows(None)
        .into_iter()
        .find(|r| r.fingerprint.contains("killed_by_alarm"))
        .unwrap();
    assert!(!alarm.due(2_000));
}

#[test]
fn the_log_keeps_fixed_reasons_and_account_ids_never_output_or_emails() {
    let data = scratch("mistakes-plain");
    let folder = data.to_string_lossy().into_owned();
    let mut checks = Outcome::new(Tool::Claude);
    checks.model = Some("opus".into());
    checks.code = Some(CHECKS_FAILED.into());
    checks.account = Some("someone@example.com".into());
    checks.error = Some("error[E0425]: secret_token not found".into());
    checks.checks = Some("test foo ... FAILED\npanicked at token=abc".into());
    let mut expired = Outcome::new(Tool::Agy);
    expired.timed_out = true;
    expired.error = Some("stderr: login for someone@example.com failed".into());
    expired.attempt_accounts = vec!["acct-2".into()];
    assert!(note(&data, &checks, &folder, "c", 1));
    assert!(note(&data, &expired, &folder, "e", 2));
    let ledger = Ledger::new(&data);
    let run = |print: &str| {
        ledger.get(&folder, print).unwrap().hits[0]
            .example
            .run
            .clone()
            .unwrap()
    };
    let hidden = account_id("someone@example.com");
    assert!(!hidden.contains('@'));
    assert_eq!(hidden, account_id("Someone@Example.com"));
    assert_eq!(
        run("delegate:checks_failed:claude"),
        notchling_locale::delegate::mistake_example(
            CHECKS_FAILED,
            "claude",
            "opus",
            &hidden,
            notchling_locale::delegate::mistake_checks_failed(),
        )
    );
    assert_eq!(
        run("delegate:expired:agy"),
        notchling_locale::delegate::mistake_example(
            EXPIRED,
            "agy",
            "-",
            "acct-2",
            notchling_locale::delegate::mistake_expired(),
        )
    );
    for row in ledger.rows(None) {
        let text = format!("{row:?}");
        for leaked in ["@", "secret", "FAILED", "token", "stderr"] {
            assert!(!text.contains(leaked), "{leaked} in {text}");
        }
    }
}

#[test]
fn a_job_cut_off_by_a_used_up_limit_is_not_a_mistake() {
    let data = scratch("mistakes-limit");
    let folder = data.to_string_lossy().into_owned();
    let mut cut = stalled();
    cut.limit_used_up = true;
    assert!(!note(&data, &cut, &folder, "job", 1));
    assert!(Ledger::new(&data).rows(None).is_empty());
}

#[test]
fn a_job_that_ended_well_adds_nothing() {
    let data = scratch("mistakes-none");
    let folder = data.to_string_lossy().into_owned();
    assert!(!note(&data, &Outcome::new(Tool::Codex), &folder, "j", 1));
    assert!(Ledger::new(&data).rows(None).is_empty());
}
