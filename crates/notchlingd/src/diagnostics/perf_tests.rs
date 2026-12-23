use super::budgets;
use super::perf::{self, check, failed};
use super::perf_cli;
use serde_json::{json, Value};
use std::path::PathBuf;

struct Dir(pub PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("nl-perf-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("perf")).expect("make the folder");
        Dir(dir)
    }

    fn put(&self, file: &str, value: &Value) {
        std::fs::write(self.0.join(file), value.to_string()).expect("write");
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn no_results_file_is_not_found_and_not_a_failure() {
    let dir = Dir::new("none");
    let report = check(&dir.0, 1_000, &json!({})).expect("check");
    assert_eq!(report["found"], false);
    assert!(!failed(&report));
    assert_eq!(perf_cli::lines(&report).len(), 1);
}

#[test]
fn results_over_a_budget_are_listed_and_fail() {
    let dir = Dir::new("over");
    dir.put(
        perf::RESULTS,
        &json!({"idle_cpu_chat_percent": 5.0, "cold_start_ms": 120, "app_memory_start_mb": 90.5}),
    );
    let report = check(&dir.0, now_after(&dir), &json!({})).expect("check");
    assert_eq!(report["found"], true);
    let over = report["check"]["over"].as_array().expect("over");
    assert_eq!(over.len(), 1);
    assert_eq!(over[0]["name"], "idle_cpu_chat_percent");
    assert_eq!(report["check"]["ok"].as_array().expect("ok").len(), 2);
    assert!(failed(&report));
}

fn now_after(dir: &Dir) -> u64 {
    let at = std::fs::metadata(dir.0.join(perf::RESULTS))
        .and_then(|m| m.modified())
        .expect("modified")
        .duration_since(std::time::UNIX_EPOCH)
        .expect("epoch")
        .as_millis() as u64;
    at + 5_000
}

#[test]
fn results_within_budgets_pass_and_report_their_age() {
    let dir = Dir::new("ok");
    dir.put(perf::RESULTS, &json!({"cold_start_ms": 120}));
    let report = check(&dir.0, now_after(&dir), &json!({})).expect("check");
    assert!(!failed(&report));
    assert_eq!(report["ageSecs"], 5);
}

#[test]
fn a_soak_that_kept_growing_fails_even_within_budgets() {
    let dir = Dir::new("grow");
    dir.put(perf::RESULTS, &json!({"app_memory_day_mb": 100}));
    dir.put(perf::DETAIL, &json!({"soak": {"leveled": false}}));
    let report = check(&dir.0, now_after(&dir), &json!({})).expect("check");
    assert_eq!(report["leveled"], false);
    assert!(failed(&report));
    let leveled = Dir::new("level");
    leveled.put(perf::RESULTS, &json!({"app_memory_day_mb": 100}));
    leveled.put(perf::DETAIL, &json!({"soak": {"leveled": true}}));
    assert!(!failed(&check(&leveled.0, 0, &json!({})).expect("check")));
}

#[test]
fn results_and_budgets_can_be_given_in_the_call() {
    let dir = Dir::new("given");
    let limits = "[budgets]\ncold_start_ms = 10\napp_memory_start_mb = 1\napp_memory_day_mb = 1\nidle_cpu_chat_percent = 1\ndaemon_memory_mb = 1\nchat_scroll_frame_minstructions = 1\napp_binary_mb = 1\ndaemon_binary_mb = 1\n";
    let report = check(
        &dir.0,
        0,
        &json!({"results": {"cold_start_ms": 11}, "budgets": limits}),
    )
    .expect("check");
    assert!(failed(&report));
    assert!(check(&dir.0, 0, &json!({"results": 4})).is_err());
    assert!(check(&dir.0, 0, &json!({"budgets": "nope"})).is_err());
}

#[test]
fn every_budget_not_measured_is_skipped() {
    let report = perf::evaluate(&json!({}), &budgets::built_in());
    assert_eq!(
        report["skipped"].as_array().expect("skipped").len(),
        budgets::NAMES.len()
    );
}

#[test]
fn the_command_needs_the_word_check() {
    assert!(perf_cli::parse(&args(&["check", "--json"])).is_ok());
    assert!(perf_cli::parse(&args(&[])).is_err());
    assert!(perf_cli::parse(&args(&["check", "now"])).is_err());
    assert!(perf_cli::parse(&args(&["check", "--dry-run"])).is_err());
}

#[test]
fn the_results_file_is_read_into_the_call() {
    let dir = Dir::new("file");
    dir.put("perf/mine.json", &json!({"cold_start_ms": 250}));
    let path = dir.0.join("perf/mine.json");
    let scanned = perf_cli::parse(&args(&["check", "--results", path.to_str().expect("utf8")]))
        .expect("parse");
    assert_eq!(
        perf_cli::body_of(&scanned).expect("body")["results"]["cold_start_ms"],
        250
    );
    let missing =
        perf_cli::parse(&args(&["check", "--results", "/nope/none.json"])).expect("parse");
    assert!(perf_cli::body_of(&missing).is_err());
}
