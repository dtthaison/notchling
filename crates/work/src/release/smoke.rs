use notchling_engine::store;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const DOC: &str = "daemon/release-smoke";
pub const KEEP: usize = 200;
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Pass,
    Fail,
}

impl Outcome {
    pub fn parse(text: &str) -> Option<Outcome> {
        match text.trim().to_ascii_lowercase().as_str() {
            "pass" => Some(Outcome::Pass),
            "fail" => Some(Outcome::Fail),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Pass => "pass",
            Outcome::Fail => "fail",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Build {
    Main,
    Beta,
}

impl Build {
    pub fn parse(text: &str) -> Option<Build> {
        match text.trim().to_ascii_lowercase().as_str() {
            "main" => Some(Build::Main),
            "beta" => Some(Build::Beta),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Build::Main => "main",
            Build::Beta => "beta",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub version: String,
    pub result: Outcome,
    pub machine: String,
    pub build: Build,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beta: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoRecord,
    Failed(String),
}

impl Refusal {
    pub fn reason(&self) -> &'static str {
        match self {
            Refusal::NoRecord => "no_smoke_record",
            Refusal::Failed(_) => "smoke_failed",
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Doc {
    version: u32,
    records: Vec<Record>,
}

pub fn valid_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && part.len() <= 6
                && part.bytes().all(|b| b.is_ascii_digit())
                && (part.len() == 1 || !part.starts_with('0'))
        })
}

pub fn valid_machine(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn parse(text: Option<&str>) -> Result<Doc, String> {
    let Some(text) = text else {
        return Ok(Doc {
            version: VERSION,
            records: Vec::new(),
        });
    };
    let doc: Doc = serde_json::from_str(text)
        .map_err(|e| format!("the kept smoke records can't be read: {e}"))?;
    if doc.version != VERSION {
        return Err(format!(
            "the kept smoke records are version {}, this Notchling reads {VERSION}",
            doc.version
        ));
    }
    Ok(doc)
}

pub fn record(data_dir: &Path, record: Record) -> Result<Record, String> {
    if !valid_version(&record.version) {
        return Err(format!("{:?} is not a version like 2.1.0", record.version));
    }
    if !valid_machine(&record.machine) {
        return Err(format!("{:?} is not a machine name", record.machine));
    }
    store::update_doc(data_dir, DOC, |old| {
        let mut doc = parse(old.as_deref())?;
        doc.records.push(record.clone());
        let extra = doc.records.len().saturating_sub(KEEP);
        doc.records.drain(..extra);
        serde_json::to_string(&doc)
            .map(Some)
            .map_err(|e| e.to_string())
    })?;
    Ok(record)
}

pub fn list(data_dir: &Path, version: Option<&str>) -> Result<Vec<Record>, String> {
    let text = store::doc(data_dir, DOC)?;
    let mut records = parse(text.as_deref())?.records;
    records.retain(|r| version.is_none_or(|v| r.version == v));
    records.reverse();
    Ok(records)
}

pub fn promotion(data_dir: &Path, version: &str, beta: u32) -> Result<Record, Refusal> {
    let latest = list(data_dir, Some(version))
        .unwrap_or_default()
        .into_iter()
        .find(|r| r.build == Build::Beta && r.beta == Some(beta));
    match latest {
        None => Err(Refusal::NoRecord),
        Some(r) if r.result == Outcome::Pass => Ok(r),
        Some(r) => Err(Refusal::Failed(r.machine)),
    }
}
