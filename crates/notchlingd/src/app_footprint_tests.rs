use super::{live, Memory};
use notchling_local_api::footprint::AppReport;

fn report() -> AppReport {
    AppReport {
        pid: 42,
        at_ms: 1,
        window_secs: 60,
        chat_draws: 3,
        chat_draws_per_sec: 0.05,
        cpu_percent: 0.8,
        ..AppReport::default()
    }
}

#[test]
fn a_running_app_gets_its_memory_read_now() {
    let shown = live(report(), |pid| {
        (pid == 42).then_some(Memory {
            footprint: 300,
            resident: 200,
            peak_footprint: 400,
        })
    })
    .expect("a report");
    assert_eq!(shown.footprint_bytes, Some(300));
    assert_eq!(shown.resident_bytes, Some(200));
    assert_eq!(shown.peak_footprint_bytes, Some(400));
}

#[test]
fn an_app_that_is_gone_or_stopped_writing_shows_nothing() {
    assert!(live(report(), |_| None).is_none());
    let stale = AppReport {
        age_secs: Some(600),
        ..report()
    };
    assert!(live(stale, |_| Some(Memory::default())).is_none());
}
