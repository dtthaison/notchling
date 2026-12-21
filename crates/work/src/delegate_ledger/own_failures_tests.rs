use super::*;
use crate::checks::ledger::{Ledger, Source};
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::test_support::scratch;
use std::time::Duration;

fn hung() -> Outcome {
    let mut o = Outcome::new(Tool::Codex);
    notchling_engine::delegate::watchdog::mark(&mut o, Duration::from_secs(600));
    o.ended_unclean = true;
    o
}

#[test]
fn a_hung_builder_and_a_job_killed_by_the_alarm_are_notchlings_own_failures() {
    assert_eq!(whats_of(&hung()), vec![HUNG_BUILDER]);
    let mut clean = hung();
    clean.ended_unclean = false;
    assert!(whats_of(&clean).is_empty());
    let mut expired = Outcome::new(Tool::Agy);
    expired.timed_out = true;
    assert_eq!(whats_of(&expired), vec![KILLED_BY_ALARM]);
    assert!(whats_of(&Outcome::new(Tool::Claude)).is_empty());
}

#[test]
fn each_own_failure_gets_its_own_source_and_row() {
    let data = scratch("own-failures");
    let project = data.join("work").to_string_lossy().into_owned();
    assert_eq!(note(&data, &hung(), &project, "job-1", 1_000), 1);
    assert!(record(
        &data,
        &project,
        FD_EXHAUSTED,
        DAEMON,
        ("daemon", 2_000)
    ));
    let rows = Ledger::new(&data).rows(None);
    let keys: Vec<&str> = rows.iter().map(|r| r.fingerprint.as_str()).collect();
    assert!(keys.contains(&"notchling:hung_builder:codex"));
    assert!(keys.contains(&"notchling:fd_exhausted:daemon"));
    assert!(rows
        .iter()
        .all(|r| r.hits.iter().all(|h| h.source == Source::Own)));
    let fd = rows
        .iter()
        .find(|r| r.fingerprint.ends_with("daemon"))
        .unwrap();
    assert_eq!(
        fd.hits[0].example.run.as_deref(),
        Some(
            notchling_locale::delegate::own_failure_example(
                FD_EXHAUSTED,
                DAEMON,
                notchling_locale::delegate::own_fd_exhausted(),
            )
            .as_str()
        )
    );
}
