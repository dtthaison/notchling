use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::PathBuf;

use super::home::BotHome;

pub const DAY_MS: i64 = 86_400_000;
pub const MAX_LABEL_CHARS: usize = 80;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub at: i64,
    pub run: String,
    pub trigger: String,
    pub step: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

pub fn day_of(ms: i64) -> String {
    let days = ms.div_euclid(DAY_MS);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn dir(home: &BotHome) -> PathBuf {
    home.root().join("memory").join("journal")
}

fn label(text: &str) -> String {
    let one: String = text.chars().filter(|c| !c.is_control()).collect();
    crate::bots::outputs_scan::mask(&one)
        .0
        .chars()
        .take(MAX_LABEL_CHARS)
        .collect()
}

pub fn append(home: &BotHome, step: &Step) -> io::Result<()> {
    let folder = dir(home);
    std::fs::create_dir_all(&folder)?;
    let mut clean = step.clone();
    clean.label = label(&step.label);
    let mut line =
        serde_json::to_string(&clean).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    line.push('\n');
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(format!("{}.jsonl", day_of(step.at))))?;
    f.write_all(line.as_bytes())
}

pub fn read_day(home: &BotHome, day: &str) -> Vec<Step> {
    if !valid_day(day) {
        return Vec::new();
    }
    std::fs::read_to_string(dir(home).join(format!("{day}.jsonl")))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

pub fn scrub(home: &BotHome, matches: &dyn Fn(&str) -> bool) -> io::Result<usize> {
    let mut gone = 0;
    for day in days(home) {
        let steps = read_day(home, &day);
        let kept: Vec<&Step> = steps.iter().filter(|s| !matches(&s.label)).collect();
        if kept.len() == steps.len() {
            continue;
        }
        gone += steps.len() - kept.len();
        let path = dir(home).join(format!("{day}.jsonl"));
        if kept.is_empty() {
            std::fs::remove_file(&path)?;
            continue;
        }
        let mut text = String::new();
        for s in kept {
            text.push_str(
                &serde_json::to_string(s)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
            );
            text.push('\n');
        }
        super::home::write_atomic(&path, text.as_bytes())?;
    }
    Ok(gone)
}

pub fn valid_day(day: &str) -> bool {
    let b = day.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

pub fn days(home: &BotHome) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir(home))
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    name.strip_suffix(".jsonl")
                        .filter(|d| valid_day(d))
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_unstable_by(|a, b| b.cmp(a));
    out
}

pub fn prune(home: &BotHome, now: i64, keep_days: u32) -> io::Result<usize> {
    let oldest = day_of(now - i64::from(keep_days) * DAY_MS);
    let mut removed = 0;
    let Ok(entries) = std::fs::read_dir(dir(home)) else {
        return Ok(0);
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(day) = name.strip_suffix(".jsonl") {
            if day < oldest.as_str() {
                std::fs::remove_file(entry.path())?;
                removed += 1;
            }
        }
    }
    Ok(removed)
}
