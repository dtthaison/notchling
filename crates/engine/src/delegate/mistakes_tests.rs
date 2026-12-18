use super::*;
use crate::checks::ledger::{Ledger, Source};
use crate::delegate::options::Tool;
use crate::delegate::test_support::scratch;

fn stalled() -> Outcome {
    let mut o = Outcome::new(Tool::Codex);
    o.model = Some("gpt-6".into());
    o.account = Some("first".into());
    super::super::watchdog::mark(&mut o, std::time::Duration::from_secs(600));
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
fn a_job_that_ended_well_adds_nothing() {
    let data = scratch("mistakes-none");
    let folder = data.to_string_lossy().into_owned();
    assert!(!note(&data, &Outcome::new(Tool::Codex), &folder, "j", 1));
    assert!(Ledger::new(&data).rows(None).is_empty());
}
