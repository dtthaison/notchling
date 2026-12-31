use crate::clients::app_footprint::live;
use notchling_local_api::footprint;
use notchling_locale::diagnostics as words;
use procs::{helper_name, Probe, Proc};
use serde_json::{json, Value};
use std::path::Path;

#[path = "diagnostics/budgets.rs"]
pub mod budgets;
#[path = "diagnostics/cli.rs"]
pub mod cli;
#[path = "diagnostics/perf.rs"]
pub mod perf;
#[path = "diagnostics/perf_cli.rs"]
pub mod perf_cli;
#[path = "diagnostics/procs.rs"]
pub mod procs;
#[path = "diagnostics/ops.rs"]
pub mod serve;

#[cfg(test)]
#[path = "diagnostics/perf_tests.rs"]
mod perf_tests;
#[cfg(test)]
#[path = "diagnostics/tests.rs"]
mod tests;

pub const CACHES: [&str; 5] = [
    "daemon/search.db",
    "daemon/vectors.db",
    "models",
    "daemon/usage.db",
    "daemon/events.db",
];

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn elapsed_of(all: &[Proc], pid: u32) -> Option<u64> {
    all.iter().find(|p| p.pid == pid).map(|p| p.elapsed_secs)
}

fn app_part(data_dir: &Path, now_ms: u64, probe: &dyn Probe, all: &[Proc]) -> Value {
    let report = footprint::read(&data_dir.join("app"), now_ms)
        .and_then(|r| live(r, |pid| probe.memory(pid)));
    let Some(report) = report else {
        return Value::Null;
    };
    let pid = report.pid;
    let mut value = serde_json::to_value(&report).unwrap_or(Value::Null);
    if let Some(map) = value.as_object_mut() {
        if let Some(secs) = elapsed_of(all, pid) {
            map.insert("uptimeSecs".into(), json!(secs));
        }
        if let Some(bytes) = probe.exe_bytes(pid) {
            map.insert("binaryBytes".into(), json!(bytes));
        }
    }
    value
}

fn daemon_part(own: u32, probe: &dyn Probe, all: &[Proc]) -> Value {
    let memory = probe.memory(own);
    let row = all.iter().find(|p| p.pid == own);
    let resident = memory
        .map(|m| m.resident)
        .or_else(|| row.map(|p| p.rss_bytes));
    let cpu = probe
        .own_cpu_secs()
        .zip(row.map(|p| p.elapsed_secs.max(1)))
        .map(|(cpu, up)| (cpu / up as f64 * 10_000.0).round() / 100.0);
    let heap = probe.own_heap();
    json!({
        "pid": own,
        "footprintBytes": memory.map(|m| m.footprint),
        "residentBytes": resident,
        "heapUsedBytes": heap.map(|h| h.used),
        "heapAllocatedBytes": heap.map(|h| h.allocated),
        "cpuPercent": cpu,
        "uptimeSecs": row.map(|p| p.elapsed_secs),
        "binaryBytes": probe.exe_bytes(own),
    })
}

fn helpers_part(own: u32, all: &[Proc]) -> Value {
    let mut rows: Vec<(String, u32, u64)> = all
        .iter()
        .filter(|p| p.pid != own)
        .filter_map(|p| Some((helper_name(&p.command)?, p.pid, p.rss_bytes)))
        .collect();
    rows.sort();
    Value::Array(
        rows.into_iter()
            .map(|(name, pid, bytes)| json!({"name": name, "pid": pid, "residentBytes": bytes}))
            .collect(),
    )
}

fn size_of(path: &Path) -> Option<u64> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_dir() {
        return Some(meta.len());
    }
    let children = std::fs::read_dir(path).ok()?;
    Some(
        children
            .filter_map(Result::ok)
            .filter_map(|e| size_of(&e.path()))
            .sum(),
    )
}

fn caches_part(data_dir: &Path) -> Value {
    Value::Array(
        CACHES
            .iter()
            .filter_map(|name| Some(json!({"name": name, "bytes": size_of(&data_dir.join(name))?})))
            .collect(),
    )
}

pub fn build(data_dir: &Path, now_ms: u64, own: u32, probe: &dyn Probe) -> Value {
    let all = probe.processes();
    json!({
        "app": app_part(data_dir, now_ms, probe, &all),
        "daemon": daemon_part(own, probe, &all),
        "helpers": helpers_part(own, &all),
        "caches": caches_part(data_dir),
    })
}

fn mb(report: &Value, path: &[&str]) -> Option<f64> {
    let bytes = path.iter().try_fold(report, |v, k| v.get(*k))?.as_f64()?;
    Some(bytes / budgets::MB)
}

fn one(v: f64) -> String {
    format!("{v:.1}")
}

fn why_words(code: &str) -> &'static str {
    match code {
        "bench" => words::check_why_bench(),
        "no_app" => words::check_why_no_app(),
        "age" => words::check_why_age(),
        "not_run" => words::check_why_not_run(),
        _ => words::check_why_unread(),
    }
}

pub fn check_lines(check: &Value) -> Vec<String> {
    let rows = |key: &str| check[key].as_array().cloned().unwrap_or_default();
    let num = |row: &Value, key: &str| row[key].as_f64().map(one).unwrap_or_default();
    let mut lines: Vec<String> = rows("over")
        .iter()
        .map(|row| {
            words::check_over(
                row["name"].as_str().unwrap_or_default(),
                &num(row, "measured"),
                &num(row, "limit"),
            )
        })
        .collect();
    if lines.is_empty() {
        lines.push(words::check_ok().to_string());
    }
    lines.extend(rows("skipped").iter().map(|row| {
        words::check_skipped(
            row["name"].as_str().unwrap_or_default(),
            why_words(row["why"].as_str().unwrap_or_default()),
        )
    }));
    lines
}

pub fn lines(report: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    let app = &report["app"];
    match (mb(app, &["footprintBytes"]), app["cpuPercent"].as_f64()) {
        (Some(now), Some(cpu)) => lines.push(words::app(
            &one(now),
            &one(mb(app, &["peakFootprintBytes"]).unwrap_or(now)),
            &format!("{cpu:.1}"),
            &format!("{:.1}", app["chatDrawsPerSec"].as_f64().unwrap_or(0.0)),
        )),
        _ => lines.push(words::app_none().to_string()),
    }
    let daemon = &report["daemon"];
    let memory = mb(daemon, &["footprintBytes"]).or_else(|| mb(daemon, &["residentBytes"]));
    match memory {
        Some(now) => lines.push(words::daemon(
            &one(now),
            &format!("{:.1}", daemon["cpuPercent"].as_f64().unwrap_or(0.0)),
        )),
        None => lines.push(words::daemon_unknown().to_string()),
    }
    if let Some(size) = mb(app, &["binaryBytes"]) {
        lines.push(words::binary_app(&one(size)));
    }
    if let Some(size) = mb(daemon, &["binaryBytes"]) {
        lines.push(words::binary_daemon(&one(size)));
    }
    let helpers = report["helpers"].as_array().cloned().unwrap_or_default();
    if helpers.is_empty() {
        lines.push(words::helpers_none().to_string());
    }
    for helper in &helpers {
        let memory = mb(helper, &["residentBytes"]).unwrap_or_default();
        lines.push(words::helper(
            helper["name"].as_str().unwrap_or_default(),
            &one(memory),
        ));
    }
    for cache in report["caches"].as_array().into_iter().flatten() {
        let size = mb(cache, &["bytes"]).unwrap_or_default();
        lines.push(words::cache(
            cache["name"].as_str().unwrap_or_default(),
            &one(size),
        ));
    }
    if let Some(keys) = report["counters"]["usageKeys"].as_u64() {
        lines.push(words::usage_keys(&keys.to_string()));
    }
    if let Some(records) = report["counters"]["recordsParsed"].as_u64() {
        lines.push(words::records_parsed(&records.to_string()));
    }
    if let Some(check) = report.get("check") {
        lines.extend(check_lines(check));
    }
    lines
}
