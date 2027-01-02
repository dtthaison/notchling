use rusqlite::{params, OptionalExtension, TransactionBehavior};

use super::model::{EventKind, Level, LogEvent, Outcome, Run};
use super::store::{BotStore, StoreError};
use super::templates;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub n: i64,
    pub item: String,
    pub at: i64,
    pub kind: String,
    pub by: String,
    pub text: String,
    pub for_bot: Option<String>,
    pub used_by: Option<String>,
    pub used_ms: Option<i64>,
    pub device: Option<String>,
}

pub const STEER_CHARS: usize = 2_000;
pub const OPEN_STEERS: i64 = 5;

pub const DAY_MS: i64 = 86_400_000;

impl BotStore {
    pub fn add_note(
        &self,
        item: &str,
        kind: &str,
        by: &str,
        text: &str,
        now: i64,
    ) -> Result<i64, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM work_items WHERE id = ?1",
                params![item],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(StoreError::Missing);
        }
        tx.execute(
            "INSERT INTO work_notes (item, at_ms, kind, by, text) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![item, now, kind, by, text],
        )?;
        let n = tx.last_insert_rowid();
        let event = match kind {
            "report" => EventKind::Reported,
            "steer" => EventKind::Steered,
            _ => EventKind::Noted,
        };
        Self::log(
            &tx,
            &LogEvent {
                n: 0,
                by: "code".to_string(),
                card: None,
                device: None,
                item: item.to_string(),
                at: now,
                kind: event,
                from: None,
                to: None,
                run: None,
                count: Some(n),
            },
        )?;
        tx.commit()?;
        Ok(n)
    }

    pub fn add_steer(
        &self,
        item: &str,
        by: &str,
        device: Option<&str>,
        for_bot: Option<&str>,
        text: &str,
        now: i64,
    ) -> Result<Option<i64>, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM work_items WHERE id = ?1",
                params![item],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(StoreError::Missing);
        }
        let open: i64 = tx.query_row(
            "SELECT COUNT(*) FROM work_notes WHERE item = ?1 AND kind = 'steer' AND used_by IS NULL",
            params![item],
            |r| r.get(0),
        )?;
        if open >= OPEN_STEERS {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO work_notes (item, at_ms, kind, by, text, for_bot, device)
             VALUES (?1, ?2, 'steer', ?3, ?4, ?5, ?6)",
            params![item, now, by, text, for_bot, device],
        )?;
        let n = tx.last_insert_rowid();
        Self::log(
            &tx,
            &LogEvent {
                n: 0,
                by: by.to_string(),
                card: None,
                device: None,
                item: item.to_string(),
                at: now,
                kind: EventKind::Steered,
                from: None,
                to: None,
                run: None,
                count: Some(n),
            },
        )?;
        tx.commit()?;
        Ok(Some(n))
    }

    pub fn use_steers(&self, item: &str, bot: &str, now: i64) -> Result<Vec<Note>, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "UPDATE work_notes SET used_by = ?2, used_ms = ?3
             WHERE item = ?1 AND kind = 'steer' AND used_by IS NULL
               AND (for_bot IS NULL OR for_bot = ?2)",
            params![item, bot, now],
        )?;
        tx.commit()?;
        drop(db);
        Ok(self
            .notes(item, Some("steer"))?
            .into_iter()
            .filter(|n| n.used_by.as_deref() == Some(bot) && n.used_ms == Some(now))
            .collect())
    }

    pub fn notes(&self, item: &str, kind: Option<&str>) -> Result<Vec<Note>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT n, item, at_ms, kind, by, text, for_bot, used_by, used_ms, device FROM work_notes
             WHERE item = ?1 AND (?2 IS NULL OR kind = ?2) ORDER BY n",
        )?;
        let rows = query.query_map(params![item, kind], |r| {
            Ok(Note {
                n: r.get(0)?,
                item: r.get(1)?,
                at: r.get(2)?,
                kind: r.get(3)?,
                by: r.get(4)?,
                text: r.get(5)?,
                for_bot: r.get(6)?,
                used_by: r.get(7)?,
                used_ms: r.get(8)?,
                device: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn set_priority(&self, item: &str, priority: &str, now: i64) -> Result<(), StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE work_items SET priority = ?2, updated_ms = ?3 WHERE id = ?1",
            params![item, priority, now],
        )?;
        if changed == 0 {
            return Err(StoreError::Missing);
        }
        Self::log(
            &tx,
            &LogEvent {
                n: 0,
                by: "code".to_string(),
                card: None,
                device: None,
                item: item.to_string(),
                at: now,
                kind: EventKind::PriorityChanged,
                from: None,
                to: None,
                run: None,
                count: None,
            },
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn quota_used(&self, who: &str, kind: &str, now: i64) -> Result<u32, StoreError> {
        let day = now.div_euclid(DAY_MS);
        let used: i64 = self
            .lock()
            .query_row(
                "SELECT used FROM bot_quota WHERE who = ?1 AND day = ?2 AND kind = ?3",
                params![who, day, kind],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        Ok(u32::try_from(used).unwrap_or(u32::MAX))
    }

    pub fn give_quota(&self, who: &str, kind: &str, now: i64) -> Result<bool, StoreError> {
        Ok(self.lock().execute(
            "UPDATE bot_quota SET used = used - 1 WHERE who = ?1 AND day = ?2 AND kind = ?3 AND used > 0",
            params![who, now.div_euclid(DAY_MS), kind],
        )? == 1)
    }

    pub fn take_quota(
        &self,
        who: &str,
        kind: &str,
        cap: u32,
        now: i64,
    ) -> Result<bool, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let reserved = Self::reserve_quota(&tx, who, kind, cap, now)?;
        tx.commit()?;
        Ok(reserved)
    }

    pub fn take_quotas(
        &self,
        wants: &[(&str, &str, u32)],
        now: i64,
    ) -> Result<Option<usize>, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for (at, (who, kind, cap)) in wants.iter().enumerate() {
            if !Self::reserve_quota(&tx, who, kind, *cap, now)? {
                return Ok(Some(at));
            }
        }
        tx.commit()?;
        Ok(None)
    }

    pub(super) fn reserve_quota(
        tx: &rusqlite::Transaction<'_>,
        who: &str,
        kind: &str,
        cap: u32,
        now: i64,
    ) -> Result<bool, StoreError> {
        let day = now.div_euclid(DAY_MS);
        let used: i64 = tx
            .query_row(
                "SELECT used FROM bot_quota WHERE who = ?1 AND day = ?2 AND kind = ?3",
                params![who, day, kind],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        if used >= i64::from(cap) {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO bot_quota (who, day, kind, used) VALUES (?1, ?2, ?3, 1)
             ON CONFLICT(who, day, kind) DO UPDATE SET used = used + 1",
            params![who, day, kind],
        )?;
        tx.execute("DELETE FROM bot_quota WHERE day < ?1", params![day - 7])?;

        Ok(true)
    }

    pub fn set_paused(&self, project: Option<&str>, paused: bool) -> Result<usize, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let resumed: Vec<String> = if paused {
            Vec::new()
        } else {
            let mut ask = tx.prepare(
                "SELECT DISTINCT project FROM bot_instances
                 WHERE paused != 0 AND (?1 IS NULL OR project = ?1)",
            )?;
            let rows = ask.query_map(params![project], |r| r.get(0))?;
            rows.collect::<Result<_, _>>()?
        };
        let changed = tx.execute(
            "UPDATE bot_instances SET paused = ?2 WHERE (?1 IS NULL OR project = ?1)",
            params![project, paused],
        )?;
        for name in resumed {
            tx.execute(
                "DELETE FROM meta WHERE key = ?1",
                params![format!("{}{name}", super::verify_settings::POST_FAILS_KEY)],
            )?;
        }
        tx.commit()?;
        Ok(changed)
    }

    pub fn set_bot_paused(&self, bot: &str, project: &str) -> Result<bool, StoreError> {
        Ok(self.lock().execute(
            "UPDATE bot_instances SET paused = 1 WHERE bot = ?1 AND project = ?2 AND paused = 0",
            params![bot, project],
        )? == 1)
    }

    pub fn paused(&self, bot: &str, project: &str) -> Result<bool, StoreError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT paused FROM bot_instances WHERE bot = ?1 AND project = ?2",
                params![bot, project],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .is_some_and(|p| p != 0))
    }

    pub fn level_allows(&self, bot: &str, project: &str, recipe: &str) -> Result<bool, StoreError> {
        let found: Option<String> = self
            .lock()
            .query_row(
                "SELECT level FROM bot_instances WHERE bot = ?1 AND project = ?2",
                params![bot, project],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found
            .and_then(|level| Level::parse(&level))
            .is_some_and(|level| templates::level_allows(bot, recipe, level)))
    }

    pub fn unknown_levels(&self) -> Result<Vec<(String, String)>, StoreError> {
        let db = self.lock();
        let mut query =
            db.prepare("SELECT bot, project, level FROM bot_instances ORDER BY project, bot")?;
        let rows = query.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get::<_, String>(2)?)))?;
        let rows = rows.collect::<Result<Vec<_>, _>>()?;
        let unknown = rows.into_iter().filter(|(_, l)| Level::parse(l).is_none());
        Ok(unknown.map(|(bot, _)| bot).collect())
    }

    pub fn set_level(
        &self,
        bot: Option<&str>,
        project: &str,
        level: Level,
    ) -> Result<usize, StoreError> {
        Ok(self.lock().execute(
            "UPDATE bot_instances SET level = ?3 WHERE (?1 IS NULL OR bot = ?1) AND project = ?2",
            params![bot, project, level.as_str()],
        )?)
    }

    pub fn trigger_owner(&self, id: &str) -> Result<Option<(String, String)>, StoreError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT bot, project FROM bot_triggers WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    pub fn item_bot(&self, item: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT t.bot FROM bot_runs r
                 JOIN bot_triggers t ON t.id = r.trigger_id
                 WHERE r.item = ?1
                    OR r.id = (SELECT holder FROM work_leases WHERE item = ?1)
                 ORDER BY (r.id = (SELECT holder FROM work_leases WHERE item = ?1)) DESC,
                          r.started_ms DESC, r.rowid DESC
                 LIMIT 1",
                params![item],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn last_failed_run(
        &self,
        bot: &str,
        project: &str,
    ) -> Result<Option<(i64, Option<String>)>, StoreError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT COALESCE(r.ended_ms, r.started_ms), r.note
                 FROM bot_runs r
                 JOIN bot_triggers t ON t.id = r.trigger_id
                 WHERE t.bot = ?1 AND t.project = ?2 AND r.outcome IN ('failed', 'blocked')
                 ORDER BY COALESCE(r.ended_ms, r.started_ms) DESC, r.rowid DESC
                 LIMIT 1",
                params![bot, project],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    pub fn recent_runs(
        &self,
        bot: Option<&str>,
        project: Option<&str>,
        organization: Option<&str>,
        limit: u32,
    ) -> Result<Vec<Run>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT r.id, r.item, r.trigger_id, r.machine, r.tool, r.model, r.idem_key,
                    r.started_ms, r.ended_ms, r.outcome
             FROM bot_runs r
             LEFT JOIN bot_triggers t ON t.id = r.trigger_id
             LEFT JOIN work_items w ON w.id = r.item
             WHERE (?1 IS NULL OR t.bot = ?1)
               AND (?2 IS NULL OR COALESCE(t.project, w.project) = ?2)
               AND (?3 IS NULL OR (
                    COALESCE(t.project, w.project) IS NOT NULL
                    AND NOT EXISTS (
                        SELECT 1 FROM bot_instances i
                        WHERE i.project = COALESCE(t.project, w.project)
                          AND i.organization <> ?3)))
             ORDER BY r.started_ms DESC, r.rowid DESC LIMIT ?4",
        )?;
        let rows = query.query_map(params![bot, project, organization, limit], |r| {
            let outcome: Option<String> = r.get(9)?;
            Ok(Run {
                id: r.get(0)?,
                item: r.get(1)?,
                trigger: r.get(2)?,
                machine: r.get(3)?,
                tool: r.get(4)?,
                model: r.get(5)?,
                idem_key: r.get(6)?,
                started: r.get(7)?,
                ended: r.get(8)?,
                outcome: outcome.as_deref().and_then(Outcome::parse),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn recent_events(&self, item: &str, limit: u32) -> Result<Vec<LogEvent>, StoreError> {
        let all = self.events(item)?;
        let skip = all.len().saturating_sub(limit as usize);
        Ok(all.into_iter().skip(skip).collect())
    }

    pub fn item_by_key(&self, project: &str, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT id FROM work_items WHERE project = ?1 AND dedupe_key = ?2",
                params![project, key],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn project_priority(&self, project: &str) -> Result<String, StoreError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT priority FROM bot_priority WHERE project = ?1",
                params![project],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_else(|| "normal".to_string()))
    }

    pub fn set_project_priority(&self, project: &str, priority: &str) -> Result<(), StoreError> {
        self.lock().execute(
            "INSERT INTO bot_priority (project, priority) VALUES (?1, ?2)
             ON CONFLICT(project) DO UPDATE SET priority = ?2",
            params![project, priority],
        )?;
        Ok(())
    }

    pub fn agent_note_count(&self, item: &str) -> Result<u32, StoreError> {
        let count: i64 = self.lock().query_row(
            "SELECT COUNT(*) FROM work_notes WHERE item = ?1 AND kind = 'note' AND by <> 'app'",
            params![item],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u32)
    }
}

#[cfg(test)]
#[path = "notes_tests.rs"]
mod tests;
