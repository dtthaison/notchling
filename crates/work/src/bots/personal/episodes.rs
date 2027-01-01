use serde::{Deserialize, Serialize};
use std::ops::Range;
use std::path::PathBuf;

use super::home::{write_atomic, BotHome};
use super::journal::day_of;
use super::session::IDLE_MS;
use super::taint::RunMarks;
use super::turns::{Conversation, Turn};

pub const MAX_CHARS: usize = 1200;
pub const KEEP_DAYS: i64 = 365;
pub const KEEP_COUNT: usize = 2000;
pub const DAY_MS: i64 = 86_400_000;
pub const CODE_MADE_UNDER: usize = 4;
pub const MARK_TAINTED: &str = "tainted";
pub const MARK_PRIVATE: &str = "private";
const HEAD_CHARS: usize = 160;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    pub id: String,
    pub source: String,
    pub when: i64,
    pub ended: i64,
    pub turns: usize,
    #[serde(default = "RunMarks::unnoted")]
    pub marks: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EpisodeError {
    Exists,
    NotFound,
    Empty,
    Io(String),
}

impl EpisodeError {
    pub fn code(&self) -> &'static str {
        match self {
            EpisodeError::Exists => "episode_exists",
            EpisodeError::NotFound => "episode_not_found",
            EpisodeError::Empty => "episode_empty",
            EpisodeError::Io(_) => "io",
        }
    }
}

pub fn dir(home: &BotHome) -> PathBuf {
    home.root().join("memory").join("episodes")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 120
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn episode_id(source: &str) -> String {
    source
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect()
}

fn file_of(home: &BotHome, ep: &Episode) -> PathBuf {
    let year = day_of(ep.when)[..4].to_string();
    dir(home).join(year).join(format!("{}.json", ep.id))
}

pub fn clamp(text: &str) -> String {
    let masked = crate::bots::outputs_scan::mask(text).0;
    masked.chars().take(MAX_CHARS).collect()
}

fn first_line(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    line.trim().chars().take(HEAD_CHARS).collect()
}

pub fn code_made(turns: &[Turn]) -> String {
    let mut out = String::new();
    for t in turns {
        let asked = first_line(&t.text);
        if asked.is_empty() {
            continue;
        }
        let answered = first_line(t.visible_reply());
        out.push_str("- ");
        out.push_str(&asked);
        if !answered.is_empty() {
            out.push_str(" → ");
            out.push_str(&answered);
        }
        out.push('\n');
    }
    clamp(out.trim_end())
}

pub fn ended_ranges(conv: &Conversation, now: i64) -> Vec<Range<usize>> {
    let turns = conv.turns();
    let mut out = Vec::new();
    let mut start = 0;
    let mut last_end: Option<i64> = None;
    for (i, t) in turns.iter().enumerate() {
        let cut_here = conv.cut == Some(i) && i > start;
        let idle = last_end.is_some_and(|e| t.started - e >= IDLE_MS);
        if (cut_here || idle) && i > start {
            out.push(start..i);
            start = i;
        }
        last_end = Some(t.ended.unwrap_or(t.started).max(t.started));
    }
    let tail_ended = conv.cut == Some(turns.len()) || last_end.is_some_and(|e| now - e >= IDLE_MS);
    if start < turns.len() && tail_ended && turns[start..].iter().all(|t| t.ended.is_some()) {
        out.push(start..turns.len());
    }
    out
}

pub const WRITTEN_FILE: &str = "written.txt";

pub struct Episodes {
    home: BotHome,
}

impl Episodes {
    pub fn new(home: &BotHome) -> Episodes {
        Episodes { home: home.clone() }
    }

    pub fn written(&self) -> std::collections::HashSet<String> {
        std::fs::read_to_string(dir(&self.home).join(WRITTEN_FILE))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn note_written(&self, source: &str) -> Result<(), EpisodeError> {
        use std::io::Write;
        let io = |e: std::io::Error| EpisodeError::Io(e.to_string());
        std::fs::create_dir_all(dir(&self.home)).map_err(io)?;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir(&self.home).join(WRITTEN_FILE))
            .map_err(io)?;
        writeln!(f, "{}", source.replace(['\n', '\r'], " ")).map_err(io)
    }

    pub fn list(&self) -> Vec<Episode> {
        let mut out = Vec::new();
        let Ok(years) = std::fs::read_dir(dir(&self.home)) else {
            return out;
        };
        for y in years.flatten() {
            let Ok(files) = std::fs::read_dir(y.path()) else {
                continue;
            };
            for f in files.flatten() {
                if let Some(ep) = std::fs::read(f.path())
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Episode>(&b).ok())
                {
                    out.push(ep);
                }
            }
        }
        out.sort_by(|a, b| a.when.cmp(&b.when).then(a.id.cmp(&b.id)));
        out
    }

    pub fn since(&self, since: Option<i64>) -> Vec<Episode> {
        self.list()
            .into_iter()
            .filter(|e| since.is_none_or(|s| e.when >= s))
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<Episode> {
        if !valid_id(id) {
            return None;
        }
        self.list().into_iter().find(|e| e.id == id)
    }

    pub fn of_source(&self, source: &str) -> Option<Episode> {
        self.list().into_iter().find(|e| e.source == source)
    }

    pub fn write(&self, mut ep: Episode) -> Result<Episode, EpisodeError> {
        if !valid_id(&ep.id) {
            return Err(EpisodeError::Io("id".into()));
        }
        ep.summary = clamp(&ep.summary);
        if ep.summary.trim().is_empty() {
            return Err(EpisodeError::Empty);
        }
        ep.marks.sort();
        ep.marks.dedup();
        if self
            .list()
            .iter()
            .any(|e| e.id == ep.id || e.source == ep.source)
        {
            return Err(EpisodeError::Exists);
        }
        let path = file_of(&self.home, &ep);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| EpisodeError::Io(e.to_string()))?;
        }
        let bytes = serde_json::to_vec_pretty(&ep).map_err(|e| EpisodeError::Io(e.to_string()))?;
        write_atomic(&path, &bytes).map_err(|e| EpisodeError::Io(e.to_string()))?;
        self.note_written(&ep.source)?;
        Ok(ep)
    }

    pub fn forget(&self, id: &str) -> Result<Episode, EpisodeError> {
        let ep = self.get(id).ok_or(EpisodeError::NotFound)?;
        std::fs::remove_file(file_of(&self.home, &ep))
            .map_err(|e| EpisodeError::Io(e.to_string()))?;
        Ok(ep)
    }

    pub fn forget_source(&self, source: &str) -> Result<Option<Episode>, EpisodeError> {
        match self.of_source(source) {
            Some(ep) => self.forget(&ep.id).map(Some),
            None => Ok(None),
        }
    }

    pub fn prune(&self, now: i64) -> Result<usize, EpisodeError> {
        let all = self.list();
        let mut gone = 0;
        let unpinned: Vec<&Episode> = all.iter().filter(|e| !e.pinned).collect();
        let over = unpinned.len().saturating_sub(KEEP_COUNT);
        for (i, ep) in unpinned.iter().enumerate() {
            let old = now - ep.ended > KEEP_DAYS * DAY_MS;
            if i < over || old {
                std::fs::remove_file(file_of(&self.home, ep))
                    .map_err(|e| EpisodeError::Io(e.to_string()))?;
                gone += 1;
            }
        }
        Ok(gone)
    }

    pub fn record_ended(
        &self,
        conv: &Conversation,
        marks_of: &dyn Fn(&[Turn]) -> Vec<String>,
        now: i64,
    ) -> Result<Vec<Episode>, EpisodeError> {
        let mut out = Vec::new();
        let ranges = ended_ranges(conv, now);
        if ranges.is_empty() {
            return Ok(out);
        }
        let written = self.written();
        for range in ranges {
            let turns = &conv.turns()[range];
            let Some(first) = turns.first() else {
                continue;
            };
            let source = format!("chat:{}", first.id);
            if written.contains(&source) {
                continue;
            }
            let summary = code_made(turns);
            if summary.is_empty() {
                continue;
            }
            let ended = turns
                .iter()
                .map(|t| t.ended.unwrap_or(t.started))
                .max()
                .unwrap_or(first.started);
            let ep = Episode {
                id: episode_id(&format!("chat-{}", first.id)),
                source,
                when: first.started,
                ended,
                turns: turns.len(),
                marks: marks_of(turns),
                pinned: false,
                summary,
            };
            match self.write(ep) {
                Ok(ep) => out.push(ep),
                Err(EpisodeError::Exists) => self.note_written(&format!("chat:{}", first.id))?,
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }
}
