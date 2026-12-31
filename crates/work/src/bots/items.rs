use rusqlite::{params, OptionalExtension, TransactionBehavior};

use super::machine::{Event, State};
use super::model::{EventKind, LogEvent, WorkItem};
use super::notes::DAY_MS;
use super::store::{Actor, BotStore, StoreError};

pub const LIST_MAX: usize = 200;
pub const STALE_DAYS: i64 = 30;

#[derive(Clone, Debug, Default)]
pub struct ItemQuery {
    pub project: Option<String>,
    pub organization: Option<String>,
    pub shown: Vec<String>,
    pub mine: Option<String>,
    pub parent: Option<String>,
    pub limit: usize,
    pub before: Option<(i64, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Swept {
    pub closed: Vec<String>,
    pub unparked: Vec<String>,
    pub finished: Vec<String>,
}

pub fn cursor_of(item: &WorkItem) -> String {
    format!("{}:{}", item.updated, item.id)
}

pub fn parse_cursor(text: &str) -> Option<(i64, String)> {
    let (ms, id) = text.split_once(':')?;
    Some((ms.parse().ok()?, id.to_string()))
}

impl BotStore {
    pub fn page_items(&self, q: &ItemQuery) -> Result<(Vec<WorkItem>, Option<String>), StoreError> {
        let rows = {
            let db = self.lock();
            let mut query = db.prepare(&format!(
                "SELECT {} FROM work_items
                 WHERE (?1 IS NULL OR project = ?1)
                   AND (?2 IS NULL OR organization = ?2)
                   AND (?3 IS NULL OR proposed_by = ?3)
                   AND (?4 IS NULL OR parent = ?4)
                 ORDER BY updated_ms DESC, id DESC",
                Self::ITEM_COLUMNS
            ))?;
            let found = query.query_map(
                params![q.project, q.organization, q.mine, q.parent],
                Self::item_of,
            )?;
            found.collect::<Result<Vec<_>, _>>()?
        };
        let limit = if q.limit == 0 {
            LIST_MAX
        } else {
            q.limit.min(LIST_MAX)
        };
        let mut kept: Vec<WorkItem> = rows
            .into_iter()
            .filter(|i| q.shown.is_empty() || q.shown.iter().any(|s| s == i.state.shown()))
            .filter(|i| match &q.before {
                Some((ms, id)) => (i.updated, i.id.as_str()) < (*ms, id.as_str()),
                None => true,
            })
            .collect();
        let more = kept.len() > limit;
        kept.truncate(limit);
        let next = if more {
            kept.last().map(cursor_of)
        } else {
            None
        };
        Ok((kept, next))
    }

    pub fn children_of(&self, id: &str) -> Result<Vec<(String, State)>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT id, state FROM work_items WHERE parent = ?1 ORDER BY created_ms, id",
        )?;
        let rows = query.query_map(params![id], |r| {
            let text: String = r.get(1)?;
            Ok((r.get::<_, String>(0)?, text))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, text) = row?;
            if let Some(state) = State::parse(&text) {
                out.push((id, state));
            }
        }
        Ok(out)
    }

    pub fn set_held(
        &self,
        id: &str,
        held: bool,
        by: &str,
        card: Option<&str>,
        now: i64,
    ) -> Result<bool, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let was: Option<i64> = tx
            .query_row(
                "SELECT held FROM work_items WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(was) = was else {
            return Err(StoreError::Missing);
        };
        if (was != 0) == held {
            return Ok(false);
        }
        tx.execute(
            "UPDATE work_items SET held = ?2, updated_ms = ?3, rev = rev + 1 WHERE id = ?1",
            params![id, i64::from(held), now],
        )?;
        Self::log(
            &tx,
            &LogEvent {
                n: 0,
                by: by.to_string(),
                card: card.map(str::to_string),
                device: None,
                item: id.to_string(),
                at: now,
                kind: if held {
                    EventKind::Held
                } else {
                    EventKind::Released
                },
                from: None,
                to: None,
                run: None,
                count: None,
            },
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn set_spec(
        &self,
        id: &str,
        spec: Option<&str>,
        size: Option<&str>,
        now: i64,
    ) -> Result<(), StoreError> {
        let changed = self.lock().execute(
            "UPDATE work_items SET spec = ?2, size = ?3, updated_ms = ?4, rev = rev + 1
             WHERE id = ?1",
            params![id, spec, size, now],
        )?;
        if changed == 0 {
            return Err(StoreError::Missing);
        }
        Ok(())
    }

    pub fn bump(&self, id: &str, now: i64) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE work_items SET updated_ms = ?2, rev = rev + 1 WHERE id = ?1",
            params![id, now],
        )?;
        Ok(())
    }

    pub fn claim_park_notice(&self, id: &str, now: i64) -> Result<bool, StoreError> {
        let changed = self.lock().execute(
            "UPDATE work_items SET notice_ms = ?2
             WHERE id = ?1 AND state LIKE 'parked:%' AND notice_ms IS NULL",
            params![id, now],
        )?;
        Ok(changed == 1)
    }

    pub fn claim_park_cause(&self, id: &str, cause: &str, now: i64) -> Result<bool, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let told: Option<Option<String>> = tx
            .query_row(
                "SELECT told_cause FROM work_items
                 WHERE id = ?1 AND state LIKE 'parked:%' AND notice_ms IS NULL",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(told) = told else {
            return Ok(false);
        };
        tx.execute(
            "UPDATE work_items SET notice_ms = ?2, told_cause = ?3 WHERE id = ?1",
            params![id, now, cause],
        )?;
        tx.commit()?;
        Ok(told.as_deref() != Some(cause))
    }

    pub fn forget_park_cause(&self, id: &str) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE work_items SET told_cause = NULL WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    pub fn sweep(&self, now: i64) -> Result<Swept, StoreError> {
        let mut out = Swept::default();
        let stale = now - STALE_DAYS * DAY_MS;
        let (old, due, splits) = {
            let db = self.lock();
            let ids = |sql: &str, bound: i64| -> rusqlite::Result<Vec<String>> {
                let mut query = db.prepare(sql)?;
                let rows = query.query_map(params![bound], |r| r.get(0))?;
                rows.collect()
            };
            (
                ids(
                    "SELECT id FROM work_items WHERE state = 'proposed' AND updated_ms < ?1",
                    stale,
                )?,
                ids(
                    "SELECT id FROM work_items WHERE state LIKE 'parked:%'
                       AND until_ms IS NOT NULL AND until_ms <= ?1",
                    now,
                )?,
                ids(
                    "SELECT id FROM work_items WHERE state = 'split' AND ?1 IS NOT NULL",
                    now,
                )?,
            )
        };
        let code = Actor::code().detail("stale");
        for id in old {
            if self.apply_by(&id, Event::Closed, now, None, &code).is_ok() {
                out.closed.push(id);
            }
        }
        for id in due {
            if self.apply(&id, Event::LimitReset, now, None).is_ok() {
                out.unparked.push(id);
            }
        }
        for id in splits {
            let kids = self.children_of(&id)?;
            if !kids.is_empty()
                && kids.iter().all(|(_, s)| *s == State::Done)
                && self.apply(&id, Event::ChildrenDone, now, None).is_ok()
            {
                out.finished.push(id);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "items_tests.rs"]
mod tests;
