use super::budgets::{self, Budgets};
use super::procs::{helper_name, parse_etime, parse_ps, Probe, Proc};
use super::serve::DiagnosticsOps;
use super::*;
use crate::clients::app_footprint::Memory;
use notchling_local_api::footprint::AppReport;
use std::sync::Arc;

const OWN: u32 = 50;
const APP: u32 = 77;

struct Fake {
    procs: Vec<Proc>,
    app_memory: Option<Memory>,
}

impl Probe for Fake {
    fn processes(&self) -> Vec<Proc> {
        self.procs.clone()
    }

    fn memory(&self, pid: u32) -> Option<Memory> {
        match pid {
            OWN => Some(Memory {
                footprint: 60_000_000,
                resident: 70_000_000,
                peak_footprint: 65_000_000,
            }),
            APP => self.app_memory,
            _ => None,
        }
    }

    fn exe_bytes(&self, pid: u32) -> Option<u64> {
        match pid {
            OWN => Some(18_000_000),
            APP => Some(24_000_000),
            _ => None,
        }
    }

    fn own_cpu_secs(&self) -> Option<f64> {
        Some(3.0)
    }

    fn own_heap(&self) -> Option<notchling_platform::heap::Usage> {
        Some(notchling_platform::heap::Usage {
            used: 30_000_000,
            allocated: 50_000_000,
        })
    }
}

fn proc_row(pid: u32, rss_kb: u64, elapsed_secs: u64, command: &str) -> Proc {
    Proc {
        pid,
        rss_bytes: rss_kb * 1024,
        elapsed_secs,
        command: command.to_string(),
    }
}

fn fake(app_memory: Option<Memory>, app_age_secs: u64) -> Fake {
    Fake {
        procs: vec![
            proc_row(OWN, 68_000, 1000, "notchling daemon"),
            proc_row(APP, 150_000, app_age_secs, "Notchling"),
            proc_row(90, 8_000, 500, "dir/Helpers/notchling-embed --port x"),
            proc_row(91, 2_000, 400, "notchling agy-sidecar"),
            proc_row(92, 4_000, 400, "dir/notchling-ptyhost"),
            proc_row(93, 5_000, 400, "notchling agent run"),
            proc_row(94, 1_000, 400, "notchling status"),
        ],
        app_memory,
    }
}

fn app_memory(footprint: u64) -> Option<Memory> {
    Some(Memory {
        footprint,
        resident: footprint + 1_000_000,
        peak_footprint: footprint + 20_000_000,
    })
}

fn write_app_report(dir: &Path, at_ms: u64) {
    let report = AppReport {
        pid: APP,
        at_ms,
        window_secs: 60,
        chat_draws: 120,
        chat_draws_per_sec: 2.0,
        cpu_percent: 0.8,
        ..AppReport::default()
    };
    footprint::write(&dir.join("app"), &report).unwrap();
}

fn data_dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn etime_reads_every_ps_shape() {
    assert_eq!(parse_etime("05"), Some(5));
    assert_eq!(parse_etime("12:34"), Some(754));
    assert_eq!(parse_etime("01:02:03"), Some(3723));
    assert_eq!(
        parse_etime("2-03:04:05"),
        Some(2 * 86_400 + 3 * 3600 + 4 * 60 + 5)
    );
    assert_eq!(parse_etime("x"), None);
    assert_eq!(parse_etime("1:2:3:4"), None);
}

#[test]
fn ps_lines_keep_the_whole_command() {
    let rows = parse_ps("  12  2048  01:00 dir/notchling agy-sidecar --x\nbad line\n  13 10 5\n");
    assert_eq!(
        rows,
        vec![proc_row(12, 2048, 60, "dir/notchling agy-sidecar --x")]
    );
    assert_eq!(rows[0].rss_bytes, 2 * 1024 * 1024);
}

#[test]
fn helpers_are_found_by_program_and_first_word() {
    assert_eq!(
        helper_name("a/b/notchling-embed --x"),
        Some("embed".to_owned())
    );
    assert_eq!(helper_name("notchling-ptyhost"), Some("ptyhost".to_owned()));
    assert_eq!(
        helper_name("bin/notchling tool-sidecar"),
        Some("tool-sidecar".to_owned())
    );
    assert_eq!(helper_name("notchling agent run"), Some("agent".to_owned()));
    assert_eq!(helper_name("notchling status"), None);
    assert_eq!(helper_name("notchling"), None);
    assert_eq!(helper_name("embedder"), None);
}

#[test]
fn the_report_names_app_daemon_helpers_and_caches() {
    let dir = data_dir();
    write_app_report(dir.path(), 1_000_000);
    std::fs::create_dir_all(dir.path().join("daemon")).unwrap();
    std::fs::write(dir.path().join("daemon/search.db"), vec![0u8; 4096]).unwrap();
    std::fs::create_dir_all(dir.path().join("models/granite")).unwrap();
    std::fs::write(dir.path().join("models/granite/w.bin"), vec![0u8; 1000]).unwrap();
    std::fs::write(dir.path().join("models/top.bin"), vec![0u8; 24]).unwrap();
    let probe = fake(app_memory(120_000_000), 7200);
    let report = build(dir.path(), 1_030_000, OWN, &probe);
    let app = &report["app"];
    assert_eq!(app["footprintBytes"], 120_000_000);
    assert_eq!(app["peakFootprintBytes"], 140_000_000);
    assert_eq!(app["cpuPercent"], 0.8);
    assert_eq!(app["chatDrawsPerSec"], 2.0);
    assert_eq!(app["uptimeSecs"], 7200);
    assert_eq!(app["binaryBytes"], 24_000_000);
    let daemon = &report["daemon"];
    assert_eq!(daemon["footprintBytes"], 60_000_000);
    assert_eq!(daemon["residentBytes"], 70_000_000);
    assert_eq!(daemon["heapUsedBytes"], 30_000_000);
    assert_eq!(daemon["heapAllocatedBytes"], 50_000_000);
    assert_eq!(daemon["cpuPercent"], 0.3);
    assert_eq!(daemon["binaryBytes"], 18_000_000);
    let names: Vec<&str> = report["helpers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["agent", "agy-sidecar", "embed", "ptyhost"]);
    assert_eq!(report["helpers"][2]["residentBytes"], 8_000 * 1024);
    let caches = report["caches"].as_array().unwrap();
    assert_eq!(caches.len(), 2);
    assert_eq!(
        caches[0],
        json!({"name": "daemon/search.db", "bytes": 4096})
    );
    assert_eq!(caches[1], json!({"name": "models", "bytes": 1024}));
}

#[test]
fn no_app_report_or_a_stale_one_means_no_app() {
    let dir = data_dir();
    let probe = fake(app_memory(1), 10);
    assert!(build(dir.path(), 5, OWN, &probe)["app"].is_null());
    write_app_report(dir.path(), 1_000);
    let stale = 1_000 + 4 * footprint::EVERY_SECS * 1000;
    assert!(build(dir.path(), stale, OWN, &probe)["app"].is_null());
    let dead = fake(None, 10);
    assert!(build(dir.path(), 2_000, OWN, &dead)["app"].is_null());
}

#[test]
fn the_daemon_falls_back_to_the_process_list_for_memory() {
    struct Bare;
    impl Probe for Bare {
        fn processes(&self) -> Vec<Proc> {
            vec![proc_row(OWN, 10, 100, "notchling daemon")]
        }
        fn memory(&self, _pid: u32) -> Option<Memory> {
            None
        }
        fn exe_bytes(&self, _pid: u32) -> Option<u64> {
            None
        }
        fn own_cpu_secs(&self) -> Option<f64> {
            None
        }
        fn own_heap(&self) -> Option<notchling_platform::heap::Usage> {
            None
        }
    }
    let report = build(data_dir().path(), 0, OWN, &Bare);
    assert_eq!(report["daemon"]["residentBytes"], 10 * 1024);
    assert!(report["daemon"]["footprintBytes"].is_null());
    assert!(report["daemon"]["heapUsedBytes"].is_null());
    assert!(report["daemon"]["cpuPercent"].is_null());
    assert!(lines(&report).iter().any(|l| l.starts_with("Daemon:")));
}

#[test]
fn the_built_in_budgets_are_the_agreed_numbers() {
    let budgets = budgets::parse(budgets::BUILT_IN).unwrap();
    let want = [
        ("cold_start_ms", 300.0),
        ("app_memory_start_mb", 150.0),
        ("app_memory_day_mb", 400.0),
        ("idle_cpu_chat_percent", 2.0),
        ("daemon_memory_mb", 150.0),
        ("chat_scroll_frame_minstructions", 24.0),
        ("app_binary_mb", 30.0),
        ("daemon_binary_mb", 40.0),
    ];
    assert_eq!(budgets.len(), want.len());
    for (name, limit) in want {
        assert_eq!(budgets[name], limit, "{name}");
    }
}

fn good_text() -> String {
    let mut text = String::from("# note\n[budgets]\n");
    for name in budgets::NAMES {
        text.push_str(&format!("{name} = 10 # ceiling\n"));
    }
    text
}

#[test]
fn bad_budget_files_are_refused_with_the_reason() {
    assert_eq!(budgets::parse(&good_text()).unwrap().len(), 8);
    let missing = good_text().replace("app_binary_mb = 10 # ceiling\n", "");
    assert!(budgets::parse(&missing)
        .unwrap_err()
        .contains("app_binary_mb"));
    let unknown = format!("{}warm_start_ms = 1\n", good_text());
    assert!(budgets::parse(&unknown)
        .unwrap_err()
        .contains("warm_start_ms"));
    let twice = format!("{}cold_start_ms = 1\n", good_text());
    assert!(budgets::parse(&twice).unwrap_err().contains("second"));
    let zero = good_text().replace("cold_start_ms = 10", "cold_start_ms = 0");
    assert!(budgets::parse(&zero).unwrap_err().contains("above zero"));
    let words = good_text().replace("cold_start_ms = 10", "cold_start_ms = fast");
    assert!(budgets::parse(&words).is_err());
    assert!(budgets::parse("[other]\n").is_err());
    assert!(budgets::parse("cold_start_ms = 10\n").is_err());
}

fn limits(value: f64) -> Budgets {
    budgets::NAMES
        .iter()
        .map(|n| (n.to_string(), value))
        .collect()
}

fn find<'a>(rows: &'a Value, key: &str, name: &str) -> &'a Value {
    rows[key]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == name)
        .unwrap_or(&Value::Null)
}

#[test]
fn a_young_app_is_held_to_the_start_budget_and_an_old_one_to_the_day_budget() {
    let dir = data_dir();
    write_app_report(dir.path(), 1_000_000);
    let mut budgets = budgets::built_in();
    budgets.insert("app_memory_start_mb".into(), 100.0);
    budgets.insert("app_memory_day_mb".into(), 100.0);
    let young = build(
        dir.path(),
        1_010_000,
        OWN,
        &fake(app_memory(120_000_000), 600),
    );
    let check = budgets::evaluate(&young, &budgets);
    assert_eq!(
        find(&check, "over", "app_memory_start_mb")["measured"],
        120.0
    );
    assert_eq!(find(&check, "skipped", "app_memory_day_mb")["why"], "age");
    let old = build(
        dir.path(),
        1_010_000,
        OWN,
        &fake(app_memory(120_000_000), 90_000),
    );
    let check = budgets::evaluate(&old, &budgets);
    assert_eq!(find(&check, "over", "app_memory_day_mb")["limit"], 100.0);
    assert_eq!(find(&check, "skipped", "app_memory_start_mb")["why"], "age");
}

#[test]
fn check_lists_over_ok_and_skipped() {
    let dir = data_dir();
    write_app_report(dir.path(), 1_000_000);
    let report = build(
        dir.path(),
        1_010_000,
        OWN,
        &fake(app_memory(120_000_000), 90_000),
    );
    let check = budgets::evaluate(&report, &budgets::built_in());
    assert!(!budgets::is_over(&check));
    assert_eq!(find(&check, "ok", "app_binary_mb")["measured"], 24.0);
    assert_eq!(find(&check, "ok", "daemon_memory_mb")["measured"], 60.0);
    assert_eq!(find(&check, "ok", "idle_cpu_chat_percent")["measured"], 0.8);
    assert_eq!(find(&check, "skipped", "cold_start_ms")["why"], "bench");
    assert_eq!(
        find(&check, "skipped", "chat_scroll_frame_minstructions")["why"],
        "bench"
    );
    let tight = budgets::evaluate(&report, &limits(0.5));
    assert!(budgets::is_over(&tight));
    assert_eq!(tight["over"].as_array().unwrap().len(), 5);
}

#[test]
fn without_an_app_its_budgets_are_skipped_not_failed() {
    let report = build(data_dir().path(), 0, OWN, &fake(None, 10));
    let check = budgets::evaluate(&report, &limits(0.001));
    assert_eq!(find(&check, "skipped", "app_binary_mb")["why"], "no_app");
    assert_eq!(
        find(&check, "skipped", "idle_cpu_chat_percent")["why"],
        "no_app"
    );
    assert_eq!(
        find(&check, "over", "daemon_memory_mb")["name"],
        "daemon_memory_mb"
    );
    assert_eq!(
        find(&check, "over", "daemon_binary_mb")["name"],
        "daemon_binary_mb"
    );
}

#[test]
fn the_op_checks_only_when_asked_and_refuses_bad_budgets() {
    let dir = data_dir();
    let ops = DiagnosticsOps::new(dir.path().to_path_buf(), Arc::new(fake(None, 10)));
    let plain = ops.report(&json!({})).unwrap();
    assert!(plain.get("check").is_none());
    let checked = ops.report(&json!({"check": true})).unwrap();
    assert!(checked["check"]["skipped"].as_array().unwrap().len() >= 3);
    let own = ops
        .report(&json!({"check": true, "budgets": good_text()}))
        .unwrap();
    assert_eq!(
        own["check"]["ok"].as_array().unwrap().len()
            + own["check"]["over"].as_array().unwrap().len()
            + own["check"]["skipped"].as_array().unwrap().len(),
        8
    );
    assert!(ops
        .report(&json!({"check": true, "budgets": "nonsense"}))
        .is_err());
}

#[test]
fn the_report_prints_one_line_each_and_the_check_lines() {
    let dir = data_dir();
    write_app_report(dir.path(), 1_000_000);
    let mut report = build(
        dir.path(),
        1_010_000,
        OWN,
        &fake(app_memory(120_000_000), 90_000),
    );
    report["check"] = budgets::evaluate(&report, &limits(0.5));
    let text = lines(&report).join("\n");
    assert!(
        text.contains("App: 120.0 MB in use, 140.0 MB at most, 0.8% CPU"),
        "{text}"
    );
    assert!(text.contains("Daemon: 60.0 MB in use"), "{text}");
    assert!(text.contains("App program: 24.0 MB"), "{text}");
    assert!(text.contains("Helper embed: 8.2 MB"), "{text}");
    assert!(
        text.contains("Over budget: app_binary_mb is 24.0, the budget is 0.5"),
        "{text}"
    );
    assert!(
        text.contains("Not checked: cold_start_ms (measured by the benchmark)"),
        "{text}"
    );
}

#[test]
fn a_clean_check_says_so() {
    let check = json!({"over": [], "ok": [], "skipped": []});
    assert_eq!(
        check_lines(&check),
        vec!["Within every budget that could be measured.".to_string()]
    );
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_command_takes_check_and_a_budgets_file_only_with_check() {
    assert!(cli::parse(&args(&[])).is_ok());
    assert!(cli::parse(&args(&["--json", "--check"])).is_ok());
    assert!(cli::parse(&args(&["--budgets", "b.toml"])).is_err());
    assert!(cli::parse(&args(&["--check", "extra"])).is_err());
    assert!(cli::parse(&args(&["--check", "--bogus"])).is_err());
    assert!(cli::parse(&args(&["--help"])).is_err());
}

#[test]
fn a_budgets_file_is_read_and_checked_before_it_is_sent() {
    let dir = data_dir();
    let good = dir.path().join("good.toml");
    std::fs::write(&good, good_text()).unwrap();
    let scanned = cli::parse(&args(&["--check", "--budgets", good.to_str().unwrap()])).unwrap();
    let body = cli::body_of(&scanned).unwrap();
    assert_eq!(body["check"], true);
    assert_eq!(body["budgets"], good_text());
    let bad = dir.path().join("bad.toml");
    std::fs::write(&bad, "nonsense").unwrap();
    let scanned = cli::parse(&args(&["--check", "--budgets", bad.to_str().unwrap()])).unwrap();
    assert!(cli::body_of(&scanned)
        .unwrap_err()
        .contains("can't be used"));
    let gone = dir.path().join("gone.toml");
    let scanned = cli::parse(&args(&["--check", "--budgets", gone.to_str().unwrap()])).unwrap();
    assert!(cli::body_of(&scanned).is_err());
}

#[test]
fn the_report_counts_the_usage_keys_held_and_the_records_parsed() {
    use notchling_engine::cost::tracker::{Root, CLAUDE_CODE};
    use notchling_engine::cost::{CostService, Tracker};
    use notchling_engine::delegate::record_cache;

    let dir = data_dir();
    let project = dir.path().join("projects/-w");
    std::fs::create_dir_all(&project).unwrap();
    let line = json!({
        "type": "assistant", "timestamp": "2026-12-20T00:00:00Z", "requestId": "r",
        "message": {"id": "m", "model": "claude-opus-5-5", "usage": {"output_tokens": 1}},
    });
    std::fs::write(project.join("a.jsonl"), format!("{line}\n")).unwrap();
    let cost = CostService::new(Tracker::new(
        vec![Root {
            dir: dir.path().join("projects"),
            channel: CLAUDE_CODE,
        }],
        Some(dir.path().join("data")),
        None,
        Arc::new(notchling_engine::catalog::Catalog::built_in()),
    ));
    let ops = DiagnosticsOps::new(dir.path().to_path_buf(), Arc::new(fake(None, 10)))
        .with_cost(cost.clone());
    let folder = dir.path().join("delegations");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("torn.json"), "{").unwrap();

    cost.refresh(1_798_266_000.0);
    record_cache::read_now(&folder);
    let report = ops.report(&json!({})).unwrap();

    assert_eq!(report["counters"]["usageKeys"], 1);
    let parsed = report["counters"]["recordsParsed"].as_u64().unwrap();
    assert!(parsed >= 1, "{parsed}");
    let text = lines(&report).join("\n");
    assert!(text.contains("Usage count keys held: 1"), "{text}");
    assert!(text.contains("Delegation records parsed:"), "{text}");
}
