use super::{Consent, ConsentStore, HOUR_MS, SESSION};
use crate::transcript::chat::images::ALLOWED_EXTENSIONS;
use rusqlite::{params, Connection, Row};

pub const SAY_WINDOWS: [(&str, i64); 2] = [("8h", 8 * HOUR_MS), ("7d", 7 * 24 * HOUR_MS)];

const COLUMNS: &str =
    "id, tool, sender, receiver, receiver_name, organization, made_ms, expires_ms";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SayGrant {
    pub id: String,
    pub tool: String,
    pub sender: String,
    pub receiver: String,
    pub receiver_name: String,
    pub organization: String,
    pub made_ms: i64,
    pub expires_ms: i64,
}

pub fn say_window(word: &str) -> Option<i64> {
    SAY_WINDOWS
        .iter()
        .find(|(name, _)| *name == word)
        .map(|(_, ms)| *ms)
}

const BLANKS: [char; 5] = ['\u{ad}', '\u{180e}', '\u{200b}', '\u{2060}', '\u{feff}'];

fn blank(c: char) -> bool {
    c.is_whitespace()
        || BLANKS.contains(&c)
        || matches!(c, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2061}'..='\u{2069}')
}

fn image_file(word: &str) -> bool {
    let word = word
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_ascii_lowercase();
    word.rsplit_once('.').is_some_and(|(stem, extension)| {
        !stem.is_empty() && ALLOWED_EXTENSIONS.contains(&extension)
    })
}

fn image_path(line: &str) -> bool {
    let mut words = line.split_whitespace();
    let pathed = line.contains(['/', '\\']) || words.clone().count() == 1;
    pathed && words.any(image_file)
}

pub fn plain_message(text: &str) -> bool {
    !text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        && !text.trim_start_matches(blank).starts_with(['/', '!'])
        && !text.split(['\n', '\r']).any(image_path)
}

pub fn offers_windows(row: &Consent) -> bool {
    row.change["message"].as_str().is_some_and(plain_message)
        && SayGrant::from_card(row, 0, row.created_ms).is_some()
}

impl SayGrant {
    pub fn holds(&self, now: i64) -> bool {
        self.made_ms <= now && now < self.expires_ms
    }

    pub fn is_sender(&self, tool: &str, session: &str) -> bool {
        self.tool == tool && self.sender == session
    }

    pub fn is_receiver(&self, tool: &str, session: &str) -> bool {
        self.receiver == session
            || self
                .receiver
                .split_once(':')
                .is_some_and(|(prefix, rest)| prefix == tool && rest == session)
    }

    pub fn touches(&self, row: &str) -> bool {
        let bare = |id: &'_ str| id.split_once(':').map(|(_, rest)| rest.to_owned());
        self.receiver == row
            || self.sender == row
            || bare(row).is_some_and(|rest| self.sender == rest)
    }

    pub fn from_card(row: &Consent, window_ms: i64, now: i64) -> Option<SayGrant> {
        if row.kind != SESSION || !row.verified || row.change["action"].as_str() != Some("say") {
            return None;
        }
        let sender = row.session.clone().filter(|s| !s.is_empty())?;
        let receiver = row.change["session"].as_str().filter(|s| !s.is_empty())?;
        let organization = row.change["organization"].as_str()?;
        if row.organization.as_deref() != Some(organization) {
            return None;
        }
        let grant = SayGrant {
            id: row.id.clone(),
            tool: row.tool.clone(),
            sender,
            receiver: receiver.to_owned(),
            receiver_name: row.change["name"].as_str().unwrap_or_default().to_owned(),
            organization: organization.to_owned(),
            made_ms: now,
            expires_ms: now.saturating_add(window_ms),
        };
        (!grant.is_receiver(&grant.tool, &grant.sender)).then_some(grant)
    }
}

fn row_of(r: &Row) -> rusqlite::Result<SayGrant> {
    Ok(SayGrant {
        id: r.get(0)?,
        tool: r.get(1)?,
        sender: r.get(2)?,
        receiver: r.get(3)?,
        receiver_name: r.get(4)?,
        organization: r.get(5)?,
        made_ms: r.get(6)?,
        expires_ms: r.get(7)?,
    })
}

fn open_rows(db: &Connection) -> Result<Vec<SayGrant>, String> {
    let sql = format!("SELECT {COLUMNS} FROM say_grants WHERE ended_ms IS NULL ORDER BY made_ms");
    let mut query = db.prepare_cached(&sql).map_err(|e| e.to_string())?;
    let rows = query.query_map([], row_of).map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

fn close(db: &Connection, id: &str, now: i64) -> Result<bool, String> {
    db.execute(
        "UPDATE say_grants SET ended_ms = ?2 WHERE id = ?1 AND ended_ms IS NULL",
        params![id, now],
    )
    .map(|changed| changed == 1)
    .map_err(|e| e.to_string())
}

impl ConsentStore {
    pub fn add_say_grant(&self, grant: &SayGrant) -> Result<Vec<SayGrant>, String> {
        let db = self.lock();
        let mut replaced = Vec::new();
        let mut expires_ms = grant.expires_ms;
        for old in open_rows(&db)? {
            let same = old.tool == grant.tool
                && old.sender == grant.sender
                && old.receiver == grant.receiver
                && old.organization == grant.organization;
            if same && close(&db, &old.id, grant.made_ms)? {
                expires_ms = expires_ms.max(old.expires_ms);
                replaced.push(old);
            }
        }
        db.execute(
            "INSERT INTO say_grants (id, tool, sender, receiver, receiver_name, organization, \
             made_ms, expires_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                grant.id,
                grant.tool,
                grant.sender,
                grant.receiver,
                grant.receiver_name,
                grant.organization,
                grant.made_ms,
                expires_ms
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(replaced)
    }

    pub fn say_grants(&self, now: i64) -> Result<Vec<SayGrant>, String> {
        let mut rows = open_rows(&self.lock())?;
        rows.retain(|g| g.expires_ms > now);
        Ok(rows)
    }

    pub fn end_say_grant(&self, id: &str, now: i64) -> Result<bool, String> {
        close(&self.lock(), id, now)
    }

    pub fn expire_say_grants(&self, now: i64) -> Result<Vec<SayGrant>, String> {
        let db = self.lock();
        let mut ended = Vec::new();
        for grant in open_rows(&db)? {
            if grant.expires_ms <= now && close(&db, &grant.id, now)? {
                ended.push(grant);
            }
        }
        Ok(ended)
    }
}
