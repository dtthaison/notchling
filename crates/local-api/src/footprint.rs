use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FILE: &str = "footprint.json";

pub const EVERY_SECS: u64 = 60;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppReport {
    pub pid: u32,
    pub at_ms: u64,
    pub window_secs: u64,
    pub chat_draws: u64,
    pub chat_draws_per_sec: f64,
    pub cpu_percent: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footprint_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resident_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_footprint_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heap_used_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heap_allocated_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Held>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    #[serde(default)]
    pub stores: BTreeMap<String, Store>,
    #[serde(default)]
    pub picture_bytes: u64,
    #[serde(default)]
    pub terminal_tabs: u64,
    #[serde(default)]
    pub terminal_rows: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Store {
    #[serde(default)]
    pub entries: u64,
    #[serde(default)]
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub at_ms: u64,
    pub chat_draws: u64,
    pub cpu_ms: f64,
}

pub fn path(app_dir: &Path) -> PathBuf {
    app_dir.join(FILE)
}

pub fn report(pid: u32, before: Sample, now: Sample) -> AppReport {
    let window_ms = now.at_ms.saturating_sub(before.at_ms);
    let draws = now.chat_draws.saturating_sub(before.chat_draws);
    let secs = window_ms as f64 / 1000.0;
    let per_sec = if secs > 0.0 { draws as f64 / secs } else { 0.0 };
    let cpu = if window_ms > 0 {
        ((now.cpu_ms - before.cpu_ms).max(0.0) / window_ms as f64) * 100.0
    } else {
        0.0
    };
    AppReport {
        pid,
        at_ms: now.at_ms,
        window_secs: window_ms / 1000,
        chat_draws: draws,
        chat_draws_per_sec: round2(per_sec),
        cpu_percent: round2(cpu),
        ..AppReport::default()
    }
}

pub fn read(app_dir: &Path, now_ms: u64) -> Option<AppReport> {
    let text = std::fs::read_to_string(path(app_dir)).ok()?;
    let mut report: AppReport = serde_json::from_str(&text).ok()?;
    report.age_secs = Some(now_ms.saturating_sub(report.at_ms) / 1000);
    Some(report)
}

pub fn write(app_dir: &Path, report: &AppReport) -> std::io::Result<()> {
    std::fs::create_dir_all(app_dir)?;
    let text = serde_json::to_string(report).map_err(std::io::Error::other)?;
    let tmp = app_dir.join(format!("{FILE}.tmp"));
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, path(app_dir))
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
