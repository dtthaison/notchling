use super::footprint::*;

#[test]
fn a_minute_of_draws_and_cpu_becomes_rates() {
    let before = Sample {
        at_ms: 1_000,
        chat_draws: 10,
        cpu_ms: 500.0,
    };
    let now = Sample {
        at_ms: 61_000,
        chat_draws: 40,
        cpu_ms: 1_100.0,
    };
    let report = report(7, before, now);
    assert_eq!(report.pid, 7);
    assert_eq!(report.window_secs, 60);
    assert_eq!(report.chat_draws, 30);
    assert_eq!(report.chat_draws_per_sec, 0.5);
    assert_eq!(report.cpu_percent, 1.0);
}

#[test]
fn an_empty_window_reports_zero_and_never_divides_by_it() {
    let at = Sample {
        at_ms: 5,
        chat_draws: 3,
        cpu_ms: 2.0,
    };
    let report = report(1, at, at);
    assert_eq!(report.chat_draws_per_sec, 0.0);
    assert_eq!(report.cpu_percent, 0.0);
}

#[test]
fn a_written_report_reads_back_with_its_age() {
    let dir = std::env::temp_dir().join(format!("nl-footprint-{}", std::process::id()));
    let app_dir = dir.join("app");
    let written = AppReport {
        pid: 9,
        at_ms: 10_000,
        window_secs: 60,
        chat_draws: 4,
        chat_draws_per_sec: 0.07,
        cpu_percent: 0.4,
        ..AppReport::default()
    };
    write(&app_dir, &written).expect("write");
    let read_back = read(&app_dir, 25_000).expect("read");
    assert_eq!(read_back.age_secs, Some(15));
    assert_eq!(read_back.chat_draws, 4);
    assert!(read(&dir.join("none"), 0).is_none());
    std::fs::remove_dir_all(&dir).ok();
}
