use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use super::home::write_atomic;
use super::taint::RunMarks;

pub const MAX_PENDING: usize = 50;
pub const MAX_TEXT_CHARS: usize = 300;
pub const MAX_AHEAD_MS: i64 = 366 * 86_400_000;
pub const KEEP_POSTED: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub id: String,
    pub text: String,
    pub at: i64,
    pub created: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posted: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<i64>,
    #[serde(default = "RunMarks::unnoted")]
    pub marks: Vec<String>,
}

impl Reminder {
    pub fn pending(&self) -> bool {
        self.posted.is_none() && self.cancelled.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReminderError {
    Empty,
    TooLong,
    Past,
    TooFar,
    Full,
    NotFound,
    Io(String),
}

impl ReminderError {
    pub fn code(&self) -> &'static str {
        match self {
            ReminderError::Empty => "reminder_empty",
            ReminderError::TooLong => "reminder_too_long",
            ReminderError::Past => "reminder_past",
            ReminderError::TooFar => "reminder_too_far",
            ReminderError::Full => "reminders_full",
            ReminderError::NotFound => "reminder_not_found",
            ReminderError::Io(_) => "io",
        }
    }
}

pub fn path(data: &Path, organization: &str, bot: &str) -> PathBuf {
    data.join("bots")
        .join("reminders")
        .join(organization)
        .join(format!("{bot}.json"))
}

pub struct Reminders {
    path: PathBuf,
    rows: Vec<Reminder>,
}

impl Reminders {
    pub fn open(path: PathBuf) -> Reminders {
        let rows = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Reminders { path, rows }
    }

    pub fn rows(&self) -> &[Reminder] {
        &self.rows
    }

    pub fn pending(&self) -> Vec<&Reminder> {
        self.rows.iter().filter(|r| r.pending()).collect()
    }

    fn save(&self) -> Result<(), ReminderError> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| ReminderError::Io(e.to_string()))?;
        }
        let bytes = serde_json::to_vec(&self.rows).map_err(|e| ReminderError::Io(e.to_string()))?;
        write_atomic(&self.path, &bytes).map_err(|e| ReminderError::Io(e.to_string()))
    }

    pub fn add(&mut self, text: &str, at: i64, now: i64) -> Result<Reminder, ReminderError> {
        self.add_marked(text, Vec::new(), at, now)
    }

    pub fn add_marked(
        &mut self,
        text: &str,
        marks: Vec<String>,
        at: i64,
        now: i64,
    ) -> Result<Reminder, ReminderError> {
        let one: String = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let clean = crate::bots::outputs_scan::mask(one.trim()).0;
        if clean.is_empty() {
            return Err(ReminderError::Empty);
        }
        if clean.chars().count() > MAX_TEXT_CHARS {
            return Err(ReminderError::TooLong);
        }
        if at <= now {
            return Err(ReminderError::Past);
        }
        if at - now > MAX_AHEAD_MS {
            return Err(ReminderError::TooFar);
        }
        if self.pending().len() >= MAX_PENDING {
            return Err(ReminderError::Full);
        }
        let n = self.rows.len() + 1;
        let mut id = format!("r{now}-{n}");
        while self.rows.iter().any(|r| r.id == id) {
            id.push('x');
        }
        let row = Reminder {
            id,
            text: clean,
            at,
            created: now,
            posted: None,
            cancelled: None,
            marks,
        };
        self.rows.push(row.clone());
        self.save()?;
        Ok(row)
    }

    pub fn cancel(&mut self, id: &str, now: i64) -> Result<Reminder, ReminderError> {
        let row = self
            .rows
            .iter_mut()
            .find(|r| r.id == id && r.pending())
            .ok_or(ReminderError::NotFound)?;
        row.cancelled = Some(now);
        let out = row.clone();
        self.save()?;
        Ok(out)
    }

    pub fn take_due(&mut self, now: i64) -> Result<Vec<Reminder>, ReminderError> {
        let mut due = Vec::new();
        for r in self.rows.iter_mut() {
            if r.pending() && r.at <= now {
                r.posted = Some(now);
                due.push(r.clone());
            }
        }
        if due.is_empty() {
            return Ok(due);
        }
        let done: Vec<usize> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.pending())
            .map(|(i, _)| i)
            .collect();
        if done.len() > KEEP_POSTED {
            let drop: Vec<usize> = done[..done.len() - KEEP_POSTED].to_vec();
            let mut i = 0;
            self.rows.retain(|_| {
                let keep = !drop.contains(&i);
                i += 1;
                keep
            });
        }
        self.save()?;
        Ok(due)
    }

    pub fn next_at(&self) -> Option<i64> {
        self.pending().iter().map(|r| r.at).min()
    }
}
