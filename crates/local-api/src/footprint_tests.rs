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

#[test]
fn a_report_without_memory_counts_still_reads_and_the_counts_round_trip() {
    let old = r#"{"pid":9,"atMs":10,"windowSecs":60,"chatDraws":4,"chatDrawsPerSec":0.07,"cpuPercent":0.4}"#;
    let mut report: AppReport = serde_json::from_str(old).expect("an older app's file");
    assert_eq!(report.heap_used_bytes, None);
    assert_eq!(report.heap_allocated_bytes, None);
    assert_eq!(report.texture_bytes, None);
    assert_eq!((report.gpu_bytes, report.surface_bytes), (None, None));
    let written = serde_json::to_string(&report).expect("json");
    assert!(!written.contains("Bytes"), "{written}");

    report.heap_used_bytes = Some(100);
    report.heap_allocated_bytes = Some(200);
    report.texture_bytes = Some(300);
    report.gpu_bytes = Some(400);
    report.surface_bytes = Some(500);
    let text = serde_json::to_string(&report).expect("json");
    for field in [
        r#""heapUsedBytes":100"#,
        r#""heapAllocatedBytes":200"#,
        r#""textureBytes":300"#,
        r#""gpuBytes":400"#,
        r#""surfaceBytes":500"#,
    ] {
        assert!(text.contains(field), "{text}");
    }
    let read_back: AppReport = serde_json::from_str(&text).expect("json");
    assert_eq!(read_back, report);
}

#[test]
fn what_the_app_holds_is_optional_and_reads_back() {
    let old = r#"{"pid":9,"atMs":10,"windowSecs":60,"chatDraws":4,"chatDrawsPerSec":0.07,"cpuPercent":0.4}"#;
    let mut report: AppReport = serde_json::from_str(old).expect("an older app's file");
    assert_eq!(report.held, None);
    let written = serde_json::to_string(&report).expect("json");
    assert!(!written.contains("held"), "{written}");

    let mut held = Held {
        picture_bytes: 5,
        terminal_tabs: 2,
        terminal_rows: 900,
        ..Held::default()
    };
    let sessions = Store {
        entries: 6,
        bytes: 700,
    };
    held.stores.insert("sessions".to_owned(), sessions);
    report.held = Some(held);
    let text = serde_json::to_string(&report).expect("json");
    for field in [
        r#""pictureBytes":5"#,
        r#""terminalTabs":2"#,
        r#""terminalRows":900"#,
        r#""sessions":{"entries":6,"bytes":700}"#,
    ] {
        assert!(text.contains(field), "{text}");
    }
    let read_back: AppReport = serde_json::from_str(&text).expect("json");
    assert_eq!(read_back, report);
}
