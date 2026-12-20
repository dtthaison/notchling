use crate::secrets::Masker;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const VERSION: u8 = 1;
pub const SCHEMA: &str = "notchling-agent.v1";
pub const SESSION_EXTENSION: &str = "jsonl";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    Text {
        text: String,
    },
    Thinking {
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    Image {
        path: String,
        hash: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub id: String,
    pub cwd: String,
    pub endpoint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub host: String,
    pub api: String,
    pub model: String,
    pub mode: String,
    pub network: bool,
    pub sandbox: String,
    pub tool_calls: String,
    pub profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub agent: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instructions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadReceipt {
    pub path: String,
    pub hash: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Line {
    Meta(Meta),
    Queued {
        id: String,
        text: String,
        delivery: String,
        source: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outbox: Option<String>,
    },
    User {
        id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Block>,
        source: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outbox: Option<String>,
    },
    Dropped {
        id: String,
        reason: String,
    },
    TurnStart {
        turn: u32,
        model: String,
    },
    Assistant {
        id: String,
        turn: u32,
        blocks: Vec<Block>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interrupted: Option<bool>,
    },
    Permission {
        call: String,
        tool: String,
        state: String,
        by: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    ToolResult {
        call: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        content: Vec<Block>,
        error: bool,
        ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cut: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spill: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        read: Option<ReadReceipt>,
    },
    Usage {
        turn: u32,
        model: String,
        input: u64,
        cached: u64,
        output: u64,
        reasoning: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cost: Option<f64>,
        window: u64,
    },
    TurnEnd {
        turn: u32,
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Compaction {
        summary: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upto: Option<String>,
        #[serde(rename = "upTo", default, skip_serializing_if = "Option::is_none")]
        up_to: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
    },
    Title {
        text: String,
    },
    Note {
        kind: String,
        text: String,
    },
    Config {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        network: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub v: u8,
    pub ts: u64,
    #[serde(flatten)]
    pub line: Line,
}

pub fn text_blocks(text: &str) -> Vec<Block> {
    vec![Block::Text {
        text: text.to_string(),
    }]
}

pub fn date_of(ts_ms: u64) -> String {
    let (y, m, d) = civil_from_days((ts_ms / 86_400_000) as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn session_path(home: &Path, id: &str, ts_ms: u64) -> PathBuf {
    let (y, m, d) = civil_from_days((ts_ms / 86_400_000) as i64);
    home.join("sessions")
        .join(format!("{y:04}"))
        .join(format!("{m:02}"))
        .join(format!("{d:02}"))
        .join(format!("{id}.{SESSION_EXTENSION}"))
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (year + i64::from(month <= 2), month, day)
}

pub struct Writer {
    file: File,
    path: PathBuf,
    masker: Masker,
}

impl Writer {
    pub fn create(home: &Path, meta: Meta, ts_ms: u64, masker: Masker) -> std::io::Result<Writer> {
        let path = session_path(home, &meta.id, ts_ms);
        if let Some(dir) = path.parent() {
            make_dirs(dir)?;
        }
        let file = open_private(&path)?;
        let mut writer = Writer { file, path, masker };
        writer.append(ts_ms, Line::Meta(meta))?;
        Ok(writer)
    }

    pub fn append_to(path: &Path, masker: Masker) -> std::io::Result<Writer> {
        let mut file = OpenOptions::new().append(true).open(path)?;
        let ends_clean = std::fs::read(path)
            .map(|b| b.is_empty() || b.ends_with(b"\n"))
            .unwrap_or(true);
        if !ends_clean {
            file.write_all(b"\n")?;
        }
        Ok(Writer {
            file,
            path: path.to_path_buf(),
            masker,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn folder(&self) -> PathBuf {
        self.path.with_extension("")
    }

    pub fn append(&mut self, ts: u64, line: Line) -> std::io::Result<()> {
        let record = Record {
            v: VERSION,
            ts,
            line,
        };
        let text = serde_json::to_string(&record).map_err(std::io::Error::other)?;
        let mut text = self.masker.mask(&text);
        text.push('\n');
        self.file.write_all(text.as_bytes())?;
        self.file.flush()
    }
}

#[derive(Clone)]
pub struct Shared(Arc<Mutex<Writer>>);

impl Shared {
    pub fn new(writer: Writer) -> Shared {
        Shared(Arc::new(Mutex::new(writer)))
    }

    pub fn append(&self, ts: u64, line: Line) -> std::io::Result<()> {
        self.0
            .lock()
            .map_err(|_| std::io::Error::other("the transcript lock is poisoned"))?
            .append(ts, line)
    }

    pub fn path(&self) -> PathBuf {
        self.0
            .lock()
            .map(|w| w.path().to_path_buf())
            .unwrap_or_default()
    }

    pub fn folder(&self) -> PathBuf {
        self.0.lock().map(|w| w.folder()).unwrap_or_default()
    }
}

#[cfg(unix)]
pub(crate) fn make_dirs(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
pub(crate) fn make_dirs(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

#[cfg(unix)]
pub(crate) fn open_private(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .create_new(true)
        .append(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
pub(crate) fn open_private(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().create_new(true).append(true).open(path)
}

pub fn read(path: &Path) -> std::io::Result<Vec<Record>> {
    let file = File::open(path)?;
    Ok(BufReader::new(file)
        .split(b'\n')
        .filter_map(Result::ok)
        .filter_map(|line| serde_json::from_slice::<Record>(&line).ok())
        .collect())
}

pub fn parse_lines(text: &str) -> Vec<Record> {
    text.lines()
        .filter_map(|line| serde_json::from_str::<Record>(line).ok())
        .collect()
}

#[cfg(test)]
mod host_tests {
    use super::*;

    fn meta(host: &str) -> Meta {
        Meta {
            id: "s1".into(),
            cwd: "/w".into(),
            endpoint: "local".into(),
            host: host.into(),
            api: "openai".into(),
            model: "m".into(),
            mode: "ask".into(),
            network: false,
            sandbox: "none".into(),
            tool_calls: "auto".into(),
            profile: "full".into(),
            parent: None,
            agent: "1".into(),
            instructions: Vec::new(),
        }
    }

    #[test]
    fn the_meta_line_carries_the_endpoint_host() {
        let record = Record {
            v: VERSION,
            ts: 1,
            line: Line::Meta(meta("127.0.0.1")),
        };
        let text = serde_json::to_string(&record).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["host"], "127.0.0.1");
        assert_eq!(parse_lines(&text), vec![record]);
    }

    #[test]
    fn an_old_meta_line_without_a_host_still_reads() {
        let text = r#"{"v":1,"ts":1,"t":"meta","id":"s1","cwd":"/w","endpoint":"box","api":"openai","model":"m","mode":"ask","network":false,"sandbox":"none","toolCalls":"auto","profile":"full","agent":"1"}"#;
        let records = parse_lines(text);
        assert_eq!(records.len(), 1);
        match &records[0].line {
            Line::Meta(m) => assert!(m.host.is_empty()),
            _ => panic!("not a meta line"),
        }
        let empty = serde_json::to_string(&Record {
            v: VERSION,
            ts: 1,
            line: Line::Meta(meta("")),
        })
        .unwrap();
        assert!(!empty.contains("\"host\""));
    }
}
