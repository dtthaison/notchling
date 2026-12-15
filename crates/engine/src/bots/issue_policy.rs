use super::notes::DAY_MS;
use super::store::{BotStore, StoreError};
use rusqlite::{params, OptionalExtension};

pub const PER_DAY: u32 = 5;
pub const DUPLICATE_MS: i64 = 30 * DAY_MS;
pub const QUOTA_KIND: &str = "issue";

pub const SMALL: &str = "small";
pub const CARD: &str = "card";
pub const ALLOWED: &str = "allowed";
pub const DECLINED: &str = "declined";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Policy {
    #[default]
    Ask,
    Small,
    Off,
}

impl Policy {
    pub const ALL: [Policy; 3] = [Policy::Ask, Policy::Small, Policy::Off];

    pub fn parse(text: &str) -> Option<Policy> {
        Policy::ALL.into_iter().find(|p| p.as_str() == text)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Policy::Ask => "ask",
            Policy::Small => "small",
            Policy::Off => "off",
        }
    }
}

const PROTECTED_NAMES: [&str; 2] = ["agents.md", "claude.md"];
const PROTECTED_PARTS: [&str; 4] = ["account", "accounts", "setting", "settings"];

fn token_is_path(token: &str) -> bool {
    if token.contains('/') || token == ".claude" {
        return true;
    }
    token.rsplit_once('.').is_some_and(|(name, ext)| {
        !name.is_empty()
            && (1..=5).contains(&ext.len())
            && ext.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

fn path_is_protected(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let path = path.trim_start_matches("~/").trim_start_matches("./");
    let name = path.rsplit('/').next().unwrap_or(path);
    if PROTECTED_NAMES.contains(&name) || path.contains("docs/notes/") {
        return true;
    }
    if path.split('/').any(|part| part == ".claude") {
        return true;
    }
    path.split(['/', '.', '_', '-'])
        .any(|part| PROTECTED_PARTS.contains(&part))
}

fn paths<'a>(texts: &'a [&'a str]) -> impl Iterator<Item = &'a str> {
    texts.iter().flat_map(|text| {
        text.split(|c: char| !(c.is_ascii_alphanumeric() || "_./~-".contains(c)))
            .map(|token| token.trim_end_matches('.').trim_start_matches('-'))
            .filter(|token| !token.is_empty() && token_is_path(token))
    })
}

pub fn touches_protected(texts: &[&str]) -> bool {
    paths(texts).any(path_is_protected)
}

pub fn named_paths(texts: &[&str]) -> usize {
    paths(texts)
        .map(str::to_ascii_lowercase)
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

pub fn title_key(title: &str) -> String {
    title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueRow {
    pub repo: String,
    pub number: u64,
    pub organization: String,
    pub project: String,
    pub title: String,
    pub filer: String,
    pub decision: String,
    pub why: String,
    pub created_ms: i64,
    pub decided_ms: i64,
}

const FIELDS: &str =
    "repo, number, organization, project, title, filer, decision, why, created_ms, decided_ms";

fn read(r: &rusqlite::Row<'_>) -> rusqlite::Result<IssueRow> {
    Ok(IssueRow {
        repo: r.get(0)?,
        number: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
        organization: r.get(2)?,
        project: r.get(3)?,
        title: r.get(4)?,
        filer: r.get(5)?,
        decision: r.get(6)?,
        why: r.get(7)?,
        created_ms: r.get(8)?,
        decided_ms: r.get(9)?,
    })
}

impl BotStore {
    pub fn issue_policy(&self, project: &str) -> Result<Policy, StoreError> {
        let text: Option<String> = self
            .lock()
            .query_row(
                "SELECT policy FROM bot_issue_policy WHERE project = ?1",
                params![project],
                |r| r.get(0),
            )
            .optional()?;
        Ok(text.and_then(|t| Policy::parse(&t)).unwrap_or_default())
    }

    pub fn set_issue_policy(&self, project: &str, policy: Policy) -> Result<bool, StoreError> {
        let db = self.lock();
        let known: Option<i64> = db
            .query_row(
                "SELECT 1 FROM bot_instances WHERE project = ?1 LIMIT 1",
                params![project],
                |r| r.get(0),
            )
            .optional()?;
        if known.is_none() {
            return Ok(false);
        }
        db.execute(
            "INSERT INTO bot_issue_policy (project, policy) VALUES (?1, ?2)
             ON CONFLICT(project) DO UPDATE SET policy = ?2",
            params![project, policy.as_str()],
        )?;
        Ok(true)
    }

    pub fn note_issue(&self, row: &IssueRow) -> Result<(), StoreError> {
        self.lock().execute(
            "INSERT INTO bot_issues (repo, number, organization, project, title_key, title, filer,
                                     decision, why, created_ms, decided_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(repo, number) DO NOTHING",
            params![
                row.repo.to_ascii_lowercase(),
                row.number as i64,
                row.organization,
                row.project,
                title_key(&row.title),
                row.title,
                row.filer,
                row.decision,
                row.why,
                row.created_ms,
                row.decided_ms
            ],
        )?;
        Ok(())
    }

    pub fn issue_row(&self, repo: &str, number: u64) -> Result<Option<IssueRow>, StoreError> {
        Ok(self
            .lock()
            .query_row(
                &format!("SELECT {FIELDS} FROM bot_issues WHERE repo = ?1 AND number = ?2"),
                params![repo.to_ascii_lowercase(), number as i64],
                read,
            )
            .optional()?)
    }

    pub fn decide_issue(
        &self,
        repo: &str,
        number: u64,
        from: &str,
        decision: &str,
        now: i64,
    ) -> Result<bool, StoreError> {
        let changed = self.lock().execute(
            "UPDATE bot_issues SET decision = ?4, decided_ms = ?5
             WHERE repo = ?1 AND number = ?2 AND decision = ?3",
            params![
                repo.to_ascii_lowercase(),
                number as i64,
                from,
                decision,
                now
            ],
        )?;
        Ok(changed > 0)
    }

    pub fn set_issue_why(&self, repo: &str, number: u64, why: &str) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE bot_issues SET why = ?3 WHERE repo = ?1 AND number = ?2",
            params![repo.to_ascii_lowercase(), number as i64, why],
        )?;
        Ok(())
    }

    pub fn issue_is_duplicate(
        &self,
        project: &str,
        title: &str,
        since_ms: i64,
    ) -> Result<bool, StoreError> {
        let found: Option<i64> = self
            .lock()
            .query_row(
                "SELECT 1 FROM bot_issues WHERE project = ?1 AND title_key = ?2 AND created_ms >= ?3
                 LIMIT 1",
                params![project, title_key(title), since_ms],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn pending_issue_cards(&self) -> Result<Vec<IssueRow>, StoreError> {
        let db = self.lock();
        let mut stmt = db.prepare(&format!(
            "SELECT {FIELDS} FROM bot_issues WHERE decision = ?1 ORDER BY created_ms, number"
        ))?;
        let rows = stmt.query_map(params![CARD], read)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn issue_queued_by_policy(&self, repo: &str, number: u64) -> Result<bool, StoreError> {
        let found: Option<i64> = self
            .lock()
            .query_row(
                "SELECT 1 FROM bot_issues WHERE repo = ?1 AND number = ?2
                 AND decision IN (?3, ?4)",
                params![repo.to_ascii_lowercase(), number as i64, SMALL, ALLOWED],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }
}

#[cfg(test)]
#[path = "issue_policy_tests.rs"]
mod tests;
