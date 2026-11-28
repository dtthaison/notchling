use std::fmt;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use rusqlite::types::Type;
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};

use super::machine::{self, Event, Refusal, State};
use super::model::{
    ActiveHours, CatchUp, EventKind, Follow, Grant, Instance, Lease, Level, LogEvent, Outcome,
    Overlap, Run, Task, TaskStatus, TemplateRef, Trigger, TriggerKind, WorkItem,
};
use super::trigger::{validate_trigger, TriggerError, MAX_TRIGGERS};
use crate::store;

#[derive(Clone, Debug, PartialEq)]
pub enum StoreError {
    Db(String),
    Refused(Refusal),
    Trigger(TriggerError),
    Missing,
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Db(e) => write!(f, "{e}"),
            StoreError::Refused(r) => write!(f, "{r}"),
            StoreError::Trigger(e) => write!(f, "{e}"),
            StoreError::Missing => write!(f, "not found"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Db(e.to_string())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LeaseError {
    Held(Lease),
    Lost,
    Db(String),
}

impl From<rusqlite::Error> for LeaseError {
    fn from(e: rusqlite::Error) -> Self {
        LeaseError::Db(e.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunStart {
    Started(Run),
    Existing(Run),
}

impl RunStart {
    pub fn run(&self) -> &Run {
        match self {
            RunStart::Started(r) | RunStart::Existing(r) => r,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemInsert {
    pub id: String,
    pub fresh: bool,
}

pub struct BotStore {
    db: Mutex<Connection>,
}

fn parsed<T>(idx: usize, value: Option<T>) -> rusqlite::Result<T> {
    value.ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            idx,
            Type::Text,
            "unknown value".to_string().into(),
        )
    })
}

fn json_list(idx: usize, text: &str) -> rusqlite::Result<Vec<String>> {
    serde_json::from_str(text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(idx, Type::Text, Box::new(e))
    })
}

fn json_text(list: &[String]) -> String {
    serde_json::to_string(list).unwrap_or_else(|_| "[]".to_string())
}

impl BotStore {
    pub fn open(data_dir: &Path) -> Result<BotStore, String> {
        Ok(BotStore {
            db: Mutex::new(store::open(data_dir)?),
        })
    }

    pub fn in_memory_for_tests() -> BotStore {
        let db = Connection::open_in_memory().expect("in-memory database");
        store::migrate(&db).expect("migrate");
        BotStore { db: Mutex::new(db) }
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn upsert_instance(&self, i: &Instance) -> Result<(), StoreError> {
        self.lock().execute(
            "INSERT INTO bot_instances
                 (bot, project, organization, level, follow, template_id, template_version, template_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(bot, project) DO UPDATE SET
                 organization = ?3, level = ?4, follow = ?5,
                 template_id = ?6, template_version = ?7, template_hash = ?8",
            params![
                i.bot,
                i.project,
                i.organization,
                i.level.as_str(),
                i.follow.as_str(),
                i.template.id,
                i.template.version,
                i.template.hash
            ],
        )?;
        Ok(())
    }

    pub fn list_instances(
        &self,
        project: Option<&str>,
        level: Option<Level>,
    ) -> Result<Vec<Instance>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT bot, project, organization, level, follow, template_id, template_version, template_hash
             FROM bot_instances
             WHERE (?1 IS NULL OR project = ?1) AND (?2 IS NULL OR level = ?2)
             ORDER BY project, bot",
        )?;
        let rows = query.query_map(params![project, level.map(Level::as_str)], |r| {
            Ok(Instance {
                bot: r.get(0)?,
                project: r.get(1)?,
                organization: r.get(2)?,
                level: parsed(3, Level::parse(&r.get::<_, String>(3)?))?,
                follow: parsed(4, Follow::parse(&r.get::<_, String>(4)?))?,
                template: TemplateRef {
                    id: r.get(5)?,
                    version: r.get(6)?,
                    hash: r.get(7)?,
                },
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn upsert_grant(&self, g: &Grant) -> Result<(), StoreError> {
        self.lock().execute(
            "INSERT INTO bot_grants
                 (bot, project, card_id, tools, paths, network, commands, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(bot, project, card_id) DO UPDATE SET
                 tools = ?4, paths = ?5, network = ?6, commands = ?7, expires_at = ?8",
            params![
                g.bot,
                g.project,
                g.card_id,
                json_text(&g.tools),
                json_text(&g.paths),
                json_text(&g.network),
                json_text(&g.commands),
                g.expires_at
            ],
        )?;
        Ok(())
    }

    pub fn live_grants(&self, bot: &str, project: &str, now: i64) -> Result<Vec<Grant>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT bot, project, card_id, tools, paths, network, commands, expires_at
             FROM bot_grants WHERE bot = ?1 AND project = ?2 AND expires_at > ?3
             ORDER BY card_id",
        )?;
        let rows = query.query_map(params![bot, project, now], |r| {
            Ok(Grant {
                bot: r.get(0)?,
                project: r.get(1)?,
                card_id: r.get(2)?,
                tools: json_list(3, &r.get::<_, String>(3)?)?,
                paths: json_list(4, &r.get::<_, String>(4)?)?,
                network: json_list(5, &r.get::<_, String>(5)?)?,
                commands: json_list(6, &r.get::<_, String>(6)?)?,
                expires_at: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn add_trigger(&self, t: &Trigger) -> Result<(), StoreError> {
        validate_trigger(t).map_err(StoreError::Trigger)?;
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (count, shares): (i64, i64) = tx.query_row(
            "SELECT COUNT(*), COALESCE(SUM(budget_share), 0) FROM bot_triggers
             WHERE bot = ?1 AND project = ?2",
            params![t.bot, t.project],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if count as usize >= MAX_TRIGGERS {
            return Err(StoreError::Trigger(TriggerError::TooMany));
        }
        if shares + i64::from(t.budget_share) > 100 {
            return Err(StoreError::Trigger(TriggerError::Share));
        }
        let (kind, expr, tz, at, event) = match &t.kind {
            TriggerKind::Cron { expr, tz } => {
                ("cron", Some(expr.clone()), Some(tz.clone()), None, None)
            }
            TriggerKind::OneOff { at } => ("one_off", None, None, Some(*at), None),
            TriggerKind::Event { name } => ("event", None, None, None, Some(name.clone())),
            TriggerKind::Manual => ("manual", None, None, None, None),
        };
        tx.execute(
            "INSERT INTO bot_triggers
                 (id, bot, project, kind, expr, tz, at_ms, event, recipe, hours_start, hours_end,
                  overlap, catch_up, budget_share, on_flag, since_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                t.id,
                t.bot,
                t.project,
                kind,
                expr,
                tz,
                at,
                event,
                t.recipe,
                t.active_hours.map(|h| h.start_hour),
                t.active_hours.map(|h| h.end_hour),
                t.overlap.as_str(),
                t.catch_up.as_str(),
                t.budget_share,
                t.on,
                t.since
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn trigger_of(r: &Row<'_>) -> rusqlite::Result<Trigger> {
        let kind_text: String = r.get(3)?;
        let kind = match kind_text.as_str() {
            "cron" => TriggerKind::Cron {
                expr: parsed(4, r.get::<_, Option<String>>(4)?)?,
                tz: parsed(5, r.get::<_, Option<String>>(5)?)?,
            },
            "one_off" => TriggerKind::OneOff {
                at: parsed(6, r.get::<_, Option<i64>>(6)?)?,
            },
            "event" => TriggerKind::Event {
                name: parsed(7, r.get::<_, Option<String>>(7)?)?,
            },
            "manual" => TriggerKind::Manual,
            _ => return parsed(3, None),
        };
        let start: Option<u8> = r.get(9)?;
        let end: Option<u8> = r.get(10)?;
        Ok(Trigger {
            id: r.get(0)?,
            bot: r.get(1)?,
            project: r.get(2)?,
            kind,
            recipe: r.get(8)?,
            active_hours: match (start, end) {
                (Some(start_hour), Some(end_hour)) => Some(ActiveHours {
                    start_hour,
                    end_hour,
                }),
                _ => None,
            },
            overlap: parsed(11, Overlap::parse(&r.get::<_, String>(11)?))?,
            catch_up: parsed(12, CatchUp::parse(&r.get::<_, String>(12)?))?,
            budget_share: r.get(13)?,
            on: r.get(14)?,
            since: r.get(15)?,
        })
    }

    const TRIGGER_COLUMNS: &'static str = "id, bot, project, kind, expr, tz, at_ms, event, recipe,
        hours_start, hours_end, overlap, catch_up, budget_share, on_flag, since_ms";

    pub fn list_triggers(&self, bot: &str, project: &str) -> Result<Vec<Trigger>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(&format!(
            "SELECT {} FROM bot_triggers WHERE bot = ?1 AND project = ?2 ORDER BY rowid",
            Self::TRIGGER_COLUMNS
        ))?;
        let rows = query.query_map(params![bot, project], Self::trigger_of)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn remove_trigger(&self, id: &str) -> Result<bool, StoreError> {
        Ok(self
            .lock()
            .execute("DELETE FROM bot_triggers WHERE id = ?1", params![id])?
            > 0)
    }

    pub fn set_trigger_on(&self, id: &str, on: bool) -> Result<bool, StoreError> {
        Ok(self.lock().execute(
            "UPDATE bot_triggers SET on_flag = ?2 WHERE id = ?1",
            params![id, on],
        )? > 0)
    }

    pub fn mark_fired(&self, id: &str, at: i64) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE bot_triggers SET last_fired_ms = ?2 WHERE id = ?1",
            params![id, at],
        )?;
        Ok(())
    }

    pub fn last_fired(&self, id: &str) -> Result<Option<i64>, StoreError> {
        let found: Option<Option<i64>> = self
            .lock()
            .query_row(
                "SELECT last_fired_ms FROM bot_triggers WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.flatten())
    }

    pub fn trigger_running(&self, id: &str) -> Result<bool, StoreError> {
        Ok(self.lock().query_row(
            "SELECT EXISTS(SELECT 1 FROM bot_runs WHERE trigger_id = ?1 AND ended_ms IS NULL)",
            params![id],
            |r| r.get(0),
        )?)
    }

    const RUN_COLUMNS: &'static str =
        "id, item, trigger_id, machine, tool, model, idem_key, started_ms, ended_ms, outcome";

    fn run_of(r: &Row<'_>) -> rusqlite::Result<Run> {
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
            outcome: match outcome {
                Some(text) => Some(parsed(9, Outcome::parse(&text))?),
                None => None,
            },
        })
    }

    pub fn start_run(&self, run: &Run) -> Result<RunStart, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let earlier = tx
            .query_row(
                &format!(
                    "SELECT {} FROM bot_runs WHERE idem_key = ?1",
                    Self::RUN_COLUMNS
                ),
                params![run.idem_key],
                Self::run_of,
            )
            .optional()?;
        if let Some(existing) = earlier {
            return Ok(RunStart::Existing(existing));
        }
        tx.execute(
            "INSERT INTO bot_runs
                 (id, item, trigger_id, machine, tool, model, idem_key, started_ms, ended_ms, outcome)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, NULL)",
            params![
                run.id,
                run.item,
                run.trigger,
                run.machine,
                run.tool,
                run.model,
                run.idem_key,
                run.started
            ],
        )?;
        if let Some(item) = &run.item {
            Self::log(
                &tx,
                &LogEvent {
                    item: item.clone(),
                    at: run.started,
                    kind: EventKind::RunStarted,
                    from: None,
                    to: None,
                    run: Some(run.id.clone()),
                    count: None,
                },
            )?;
        }
        tx.commit()?;
        Ok(RunStart::Started(Run {
            ended: None,
            outcome: None,
            ..run.clone()
        }))
    }

    pub fn end_run(&self, id: &str, ended: i64, outcome: Outcome) -> Result<Run, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE bot_runs SET ended_ms = ?2, outcome = ?3 WHERE id = ?1 AND ended_ms IS NULL",
            params![id, ended, outcome.as_str()],
        )?;
        let run = tx
            .query_row(
                &format!("SELECT {} FROM bot_runs WHERE id = ?1", Self::RUN_COLUMNS),
                params![id],
                Self::run_of,
            )
            .optional()?
            .ok_or(StoreError::Missing)?;
        if changed > 0 {
            if let Some(item) = &run.item {
                Self::log(
                    &tx,
                    &LogEvent {
                        item: item.clone(),
                        at: ended,
                        kind: EventKind::RunEnded,
                        from: None,
                        to: None,
                        run: Some(run.id.clone()),
                        count: None,
                    },
                )?;
            }
        }
        tx.commit()?;
        Ok(run)
    }

    pub fn get_run(&self, id: &str) -> Result<Option<Run>, StoreError> {
        Ok(self
            .lock()
            .query_row(
                &format!("SELECT {} FROM bot_runs WHERE id = ?1", Self::RUN_COLUMNS),
                params![id],
                Self::run_of,
            )
            .optional()?)
    }

    pub fn runs_of_trigger(&self, trigger: &str, limit: u32) -> Result<Vec<Run>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(&format!(
            "SELECT {} FROM bot_runs WHERE trigger_id = ?1 ORDER BY started_ms DESC, rowid DESC LIMIT ?2",
            Self::RUN_COLUMNS
        ))?;
        let rows = query.query_map(params![trigger, limit], Self::run_of)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn lease_of(r: &Row<'_>) -> rusqlite::Result<Lease> {
        Ok(Lease {
            item: r.get(0)?,
            holder: r.get(1)?,
            heartbeat: r.get(2)?,
            expires: r.get(3)?,
        })
    }

    pub fn acquire(
        &self,
        item: &str,
        holder: &str,
        now: i64,
        ttl_ms: i64,
    ) -> Result<Lease, LeaseError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = tx
            .query_row(
                "SELECT item, holder, heartbeat_ms, expires_ms FROM work_leases WHERE item = ?1",
                params![item],
                Self::lease_of,
            )
            .optional()?;
        if let Some(held) = &current {
            if held.holder != holder && held.expires > now {
                return Err(LeaseError::Held(held.clone()));
            }
        }
        let lease = Lease {
            item: item.to_string(),
            holder: holder.to_string(),
            heartbeat: now,
            expires: now + ttl_ms,
        };
        tx.execute(
            "INSERT INTO work_leases (item, holder, heartbeat_ms, expires_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(item) DO UPDATE SET holder = ?2, heartbeat_ms = ?3, expires_ms = ?4",
            params![lease.item, lease.holder, lease.heartbeat, lease.expires],
        )?;
        if current.is_none_or(|c| c.holder != holder) {
            Self::log(
                &tx,
                &LogEvent {
                    item: item.to_string(),
                    at: now,
                    kind: EventKind::LeaseAcquired,
                    from: None,
                    to: None,
                    run: Some(holder.to_string()),
                    count: None,
                },
            )?;
        }
        tx.commit()?;
        Ok(lease)
    }

    pub fn heartbeat(
        &self,
        item: &str,
        holder: &str,
        now: i64,
        ttl_ms: i64,
    ) -> Result<Lease, LeaseError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = tx
            .query_row(
                "SELECT item, holder, heartbeat_ms, expires_ms FROM work_leases WHERE item = ?1",
                params![item],
                Self::lease_of,
            )
            .optional()?;
        match current {
            Some(held) if held.holder == holder && held.expires > now => {
                let lease = Lease {
                    heartbeat: now,
                    expires: now + ttl_ms,
                    ..held
                };
                tx.execute(
                    "UPDATE work_leases SET heartbeat_ms = ?2, expires_ms = ?3 WHERE item = ?1",
                    params![item, lease.heartbeat, lease.expires],
                )?;
                tx.commit()?;
                Ok(lease)
            }
            Some(held) if held.holder != holder && held.expires > now => {
                Err(LeaseError::Held(held))
            }
            _ => Err(LeaseError::Lost),
        }
    }

    pub fn release(&self, item: &str, holder: &str) -> Result<bool, StoreError> {
        Ok(self.lock().execute(
            "DELETE FROM work_leases WHERE item = ?1 AND holder = ?2",
            params![item, holder],
        )? > 0)
    }

    pub fn lease(&self, item: &str) -> Result<Option<Lease>, StoreError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT item, holder, heartbeat_ms, expires_ms FROM work_leases WHERE item = ?1",
                params![item],
                Self::lease_of,
            )
            .optional()?)
    }

    pub fn expired(&self, now: i64) -> Result<Vec<Lease>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT item, holder, heartbeat_ms, expires_ms FROM work_leases
             WHERE expires_ms <= ?1 ORDER BY expires_ms, item",
        )?;
        let rows = query.query_map(params![now], Self::lease_of)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn log(db: &Connection, e: &LogEvent) -> rusqlite::Result<()> {
        db.execute(
            "INSERT INTO work_events (item, at_ms, kind, from_state, to_state, run, count)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                e.item,
                e.at,
                e.kind.as_str(),
                e.from.map(State::as_text),
                e.to.map(State::as_text),
                e.run,
                e.count
            ],
        )?;
        Ok(())
    }

    pub fn append_event(&self, e: &LogEvent) -> Result<(), StoreError> {
        Ok(Self::log(&self.lock(), e)?)
    }

    pub fn events(&self, item: &str) -> Result<Vec<LogEvent>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT item, at_ms, kind, from_state, to_state, run, count
             FROM work_events WHERE item = ?1 ORDER BY n",
        )?;
        let rows = query.query_map(params![item], |r| {
            let from: Option<String> = r.get(3)?;
            let to: Option<String> = r.get(4)?;
            Ok(LogEvent {
                item: r.get(0)?,
                at: r.get(1)?,
                kind: parsed(2, EventKind::parse(&r.get::<_, String>(2)?))?,
                from: match from {
                    Some(t) => Some(parsed(3, State::parse(&t))?),
                    None => None,
                },
                to: match to {
                    Some(t) => Some(parsed(4, State::parse(&t))?),
                    None => None,
                },
                run: r.get(5)?,
                count: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    const ITEM_COLUMNS: &'static str = "id, project, parent, kind, title, state, owner, priority,
        dedupe_key, links, created_ms, updated_ms";

    fn item_of(r: &Row<'_>) -> rusqlite::Result<WorkItem> {
        Ok(WorkItem {
            id: r.get(0)?,
            project: r.get(1)?,
            parent: r.get(2)?,
            kind: r.get(3)?,
            title: r.get(4)?,
            state: parsed(5, State::parse(&r.get::<_, String>(5)?))?,
            owner: r.get(6)?,
            priority: r.get(7)?,
            dedupe_key: r.get(8)?,
            links: json_list(9, &r.get::<_, String>(9)?)?,
            created: r.get(10)?,
            updated: r.get(11)?,
        })
    }

    pub fn insert_item(&self, item: &WorkItem) -> Result<ItemInsert, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(key) = &item.dedupe_key {
            let earlier: Option<String> = tx
                .query_row(
                    "SELECT id FROM work_items WHERE project = ?1 AND dedupe_key = ?2",
                    params![item.project, key],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = earlier {
                return Ok(ItemInsert { id, fresh: false });
            }
        }
        tx.execute(
            "INSERT INTO work_items
                 (id, project, parent, kind, title, state, owner, priority, dedupe_key, links,
                  created_ms, updated_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                item.id,
                item.project,
                item.parent,
                item.kind,
                item.title,
                item.state.as_text(),
                item.owner,
                item.priority,
                item.dedupe_key,
                json_text(&item.links),
                item.created,
                item.updated
            ],
        )?;
        Self::log(
            &tx,
            &LogEvent {
                item: item.id.clone(),
                at: item.created,
                kind: EventKind::Created,
                from: None,
                to: Some(item.state),
                run: None,
                count: None,
            },
        )?;
        tx.commit()?;
        Ok(ItemInsert {
            id: item.id.clone(),
            fresh: true,
        })
    }

    pub fn get_item(&self, id: &str) -> Result<Option<WorkItem>, StoreError> {
        Ok(self
            .lock()
            .query_row(
                &format!("SELECT {} FROM work_items WHERE id = ?1", Self::ITEM_COLUMNS),
                params![id],
                Self::item_of,
            )
            .optional()?)
    }

    pub fn list_items(
        &self,
        project: Option<&str>,
        state: Option<State>,
    ) -> Result<Vec<WorkItem>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(&format!(
            "SELECT {} FROM work_items
             WHERE (?1 IS NULL OR project = ?1) AND (?2 IS NULL OR state = ?2)
             ORDER BY created_ms, id",
            Self::ITEM_COLUMNS
        ))?;
        let rows = query.query_map(
            params![project, state.map(State::as_text)],
            Self::item_of,
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn apply(
        &self,
        id: &str,
        event: Event,
        now: i64,
        run: Option<&str>,
    ) -> Result<State, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let text: String = tx
            .query_row(
                "SELECT state FROM work_items WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(StoreError::Missing)?;
        let from = State::parse(&text)
            .ok_or_else(|| StoreError::Db(format!("unknown state {text}")))?;
        let to = machine::transition(from, event).map_err(StoreError::Refused)?;
        tx.execute(
            "UPDATE work_items SET state = ?2, updated_ms = ?3 WHERE id = ?1",
            params![id, to.as_text(), now],
        )?;
        let count = match event {
            Event::FixFailed { attempt } => Some(i64::from(attempt)),
            Event::LimitHit { resets_at } => Some(resets_at),
            _ => None,
        };
        Self::log(
            &tx,
            &LogEvent {
                item: id.to_string(),
                at: now,
                kind: EventKind::Transitioned,
                from: Some(from),
                to: Some(to),
                run: run.map(str::to_string),
                count,
            },
        )?;
        tx.commit()?;
        Ok(to)
    }

    pub fn add_task(&self, t: &Task) -> Result<(), StoreError> {
        self.lock().execute(
            "INSERT INTO work_tasks (item, id, title, status, ord) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(item, id) DO UPDATE SET title = ?3, status = ?4, ord = ?5",
            params![t.item, t.id, t.title, t.status.as_str(), t.order],
        )?;
        Ok(())
    }

    pub fn set_task_status(
        &self,
        item: &str,
        id: &str,
        status: TaskStatus,
    ) -> Result<bool, StoreError> {
        Ok(self.lock().execute(
            "UPDATE work_tasks SET status = ?3 WHERE item = ?1 AND id = ?2",
            params![item, id, status.as_str()],
        )? > 0)
    }

    pub fn list_tasks(&self, item: &str) -> Result<Vec<Task>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT item, id, title, status, ord FROM work_tasks WHERE item = ?1 ORDER BY ord, id",
        )?;
        let rows = query.query_map(params![item], |r| {
            Ok(Task {
                item: r.get(0)?,
                id: r.get(1)?,
                title: r.get(2)?,
                status: parsed(3, TaskStatus::parse(&r.get::<_, String>(3)?))?,
                order: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::machine::{Ask, Resume};

    fn trigger(id: &str, share: u32) -> Trigger {
        Trigger {
            id: id.to_string(),
            bot: "reviewer".to_string(),
            project: "p1".to_string(),
            kind: TriggerKind::Cron {
                expr: "0 9 * * 1-5".to_string(),
                tz: "UTC+7".to_string(),
            },
            recipe: "digest".to_string(),
            active_hours: Some(ActiveHours {
                start_hour: 8,
                end_hour: 18,
            }),
            overlap: Overlap::Skip,
            catch_up: CatchUp::Merge,
            budget_share: share,
            on: true,
            since: 10,
        }
    }

    fn item(id: &str, key: Option<&str>) -> WorkItem {
        WorkItem {
            id: id.to_string(),
            project: "p1".to_string(),
            parent: None,
            kind: "bug".to_string(),
            title: "Fix it".to_string(),
            state: State::Proposed,
            owner: None,
            priority: "normal".to_string(),
            dedupe_key: key.map(str::to_string),
            links: vec!["issue:12".to_string()],
            created: 100,
            updated: 100,
        }
    }

    fn run(id: &str, key: &str) -> Run {
        Run {
            id: id.to_string(),
            item: Some("w1".to_string()),
            trigger: Some("t1".to_string()),
            machine: "mac".to_string(),
            tool: "claude".to_string(),
            model: "sonnet".to_string(),
            idem_key: key.to_string(),
            started: 1_000,
            ended: None,
            outcome: None,
        }
    }

    #[test]
    fn instances_round_trip_and_filter() {
        let s = BotStore::in_memory_for_tests();
        let mut a = Instance {
            bot: "reviewer".to_string(),
            project: "p1".to_string(),
            organization: "personal".to_string(),
            level: Level::ReviewOnly,
            follow: Follow::Follow,
            template: TemplateRef {
                id: "review-only".to_string(),
                version: 3,
                hash: "abc".to_string(),
            },
        };
        s.upsert_instance(&a).expect("insert");
        let mut b = a.clone();
        b.project = "p2".to_string();
        b.level = Level::Watch;
        s.upsert_instance(&b).expect("insert");
        assert_eq!(s.list_instances(None, None).expect("list").len(), 2);
        assert_eq!(
            s.list_instances(Some("p1"), None).expect("list"),
            vec![a.clone()]
        );
        assert_eq!(
            s.list_instances(None, Some(Level::Watch)).expect("list"),
            vec![b]
        );
        a.level = Level::Off;
        a.follow = Follow::Ejected;
        s.upsert_instance(&a).expect("update");
        assert_eq!(
            s.list_instances(Some("p1"), Some(Level::Off)).expect("list"),
            vec![a]
        );
    }

    #[test]
    fn grants_expire() {
        let s = BotStore::in_memory_for_tests();
        let g = Grant {
            bot: "reviewer".to_string(),
            project: "p1".to_string(),
            tools: vec!["Read".to_string()],
            paths: vec!["src".to_string()],
            network: vec![],
            commands: vec!["cargo test".to_string()],
            card_id: "c1".to_string(),
            expires_at: 500,
        };
        s.upsert_grant(&g).expect("grant");
        assert_eq!(s.live_grants("reviewer", "p1", 499).expect("live"), vec![g.clone()]);
        assert!(s.live_grants("reviewer", "p1", 500).expect("live").is_empty());
        assert!(g.is_live(499));
        assert!(!g.is_live(500));
    }

    #[test]
    fn triggers_round_trip_and_cap() {
        let s = BotStore::in_memory_for_tests();
        for i in 0..MAX_TRIGGERS {
            s.add_trigger(&trigger(&format!("t{i}"), 0)).expect("add");
        }
        assert_eq!(
            s.add_trigger(&trigger("extra", 0)),
            Err(StoreError::Trigger(TriggerError::TooMany))
        );
        let listed = s.list_triggers("reviewer", "p1").expect("list");
        assert_eq!(listed.len(), MAX_TRIGGERS);
        assert_eq!(listed[0], trigger("t0", 0));
        assert!(s.remove_trigger("t0").expect("remove"));
        assert!(!s.remove_trigger("t0").expect("remove"));
        s.add_trigger(&trigger("extra", 0)).expect("room again");
        let mut other = trigger("o1", 0);
        other.project = "p2".to_string();
        other.kind = TriggerKind::Event {
            name: "pr.head".to_string(),
        };
        other.active_hours = None;
        s.add_trigger(&other).expect("other project has its own cap");
        assert_eq!(s.list_triggers("reviewer", "p2").expect("list"), vec![other]);
    }

    #[test]
    fn triggers_refuse_invalid_and_over_shared() {
        let s = BotStore::in_memory_for_tests();
        let mut bad = trigger("bad", 0);
        bad.kind = TriggerKind::Cron {
            expr: "*/5 * * * *".to_string(),
            tz: "UTC".to_string(),
        };
        assert_eq!(
            s.add_trigger(&bad),
            Err(StoreError::Trigger(TriggerError::TooFrequent))
        );
        s.add_trigger(&trigger("a", 60)).expect("add");
        assert_eq!(
            s.add_trigger(&trigger("b", 41)),
            Err(StoreError::Trigger(TriggerError::Share))
        );
        s.add_trigger(&trigger("b", 40)).expect("add");
        assert!(s.add_trigger(&trigger("a", 0)).is_err(), "duplicate id");
    }

    #[test]
    fn fired_marks_and_running_check() {
        let s = BotStore::in_memory_for_tests();
        s.add_trigger(&trigger("t1", 0)).expect("add");
        assert_eq!(s.last_fired("t1").expect("last"), None);
        s.mark_fired("t1", 777).expect("mark");
        assert_eq!(s.last_fired("t1").expect("last"), Some(777));
        assert!(!s.trigger_running("t1").expect("running"));
        s.start_run(&run("r1", "k1")).expect("start");
        assert!(s.trigger_running("t1").expect("running"));
        s.end_run("r1", 2_000, Outcome::Pass).expect("end");
        assert!(!s.trigger_running("t1").expect("running"));
        assert!(s.set_trigger_on("t1", false).expect("pause"));
        assert!(!s.list_triggers("reviewer", "p1").expect("list")[0].on);
    }

    #[test]
    fn a_second_run_with_the_same_key_returns_the_first() {
        let s = BotStore::in_memory_for_tests();
        let first = s.start_run(&run("r1", "same")).expect("start");
        assert!(matches!(first, RunStart::Started(_)));
        let second = s.start_run(&run("r2", "same")).expect("start");
        assert!(matches!(second, RunStart::Existing(_)));
        assert_eq!(second.run().id, "r1");
        assert!(s.get_run("r2").expect("get").is_none());
        let third = s.start_run(&run("r3", "other")).expect("start");
        assert!(matches!(third, RunStart::Started(_)));
    }

    #[test]
    fn ending_a_run_records_the_outcome_once() {
        let s = BotStore::in_memory_for_tests();
        s.start_run(&run("r1", "k")).expect("start");
        let ended = s.end_run("r1", 2_000, Outcome::Issues).expect("end");
        assert_eq!(ended.ended, Some(2_000));
        assert_eq!(ended.outcome, Some(Outcome::Issues));
        let again = s.end_run("r1", 3_000, Outcome::Pass).expect("end");
        assert_eq!(again.ended, Some(2_000));
        assert_eq!(again.outcome, Some(Outcome::Issues));
        assert_eq!(s.end_run("nope", 1, Outcome::Pass), Err(StoreError::Missing));
        assert_eq!(s.runs_of_trigger("t1", 20).expect("runs").len(), 1);
    }

    #[test]
    fn leases_block_others_until_they_expire() {
        let s = BotStore::in_memory_for_tests();
        let first = s.acquire("w1", "run-a", 1_000, 600).expect("acquire");
        assert_eq!(first.expires, 1_600);
        match s.acquire("w1", "run-b", 1_100, 600) {
            Err(LeaseError::Held(held)) => assert_eq!(held.holder, "run-a"),
            other => panic!("expected held, got {other:?}"),
        }
        let renewed = s.acquire("w1", "run-a", 1_200, 600).expect("same holder");
        assert_eq!(renewed.expires, 1_800);
        assert!(s.expired(1_799).expect("expired").is_empty());
        assert_eq!(s.expired(1_800).expect("expired").len(), 1);
        let taken = s.acquire("w1", "run-b", 1_800, 600).expect("expired lease taken");
        assert_eq!(taken.holder, "run-b");
        assert!(s.expired(1_800).expect("expired").is_empty());
    }

    #[test]
    fn heartbeat_extends_only_a_live_lease_of_the_holder() {
        let s = BotStore::in_memory_for_tests();
        s.acquire("w1", "run-a", 1_000, 600).expect("acquire");
        let beat = s.heartbeat("w1", "run-a", 1_300, 600).expect("beat");
        assert_eq!(beat.heartbeat, 1_300);
        assert_eq!(beat.expires, 1_900);
        assert!(matches!(
            s.heartbeat("w1", "run-b", 1_400, 600),
            Err(LeaseError::Held(_))
        ));
        assert_eq!(s.heartbeat("w1", "run-a", 1_900, 600), Err(LeaseError::Lost));
        assert_eq!(s.heartbeat("nope", "run-a", 1, 1), Err(LeaseError::Lost));
        assert!(s.release("w1", "run-a").expect("release"));
        assert!(!s.release("w1", "run-a").expect("release"));
        assert!(s.lease("w1").expect("lease").is_none());
    }

    #[test]
    fn a_second_item_with_the_same_key_returns_the_first() {
        let s = BotStore::in_memory_for_tests();
        let first = s.insert_item(&item("w1", Some("k"))).expect("insert");
        assert_eq!(first, ItemInsert { id: "w1".to_string(), fresh: true });
        let second = s.insert_item(&item("w2", Some("k"))).expect("insert");
        assert_eq!(second, ItemInsert { id: "w1".to_string(), fresh: false });
        assert!(s.get_item("w2").expect("get").is_none());
        let mut elsewhere = item("w3", Some("k"));
        elsewhere.project = "p2".to_string();
        assert!(s.insert_item(&elsewhere).expect("insert").fresh);
        assert!(s.insert_item(&item("w4", None)).expect("insert").fresh);
        assert!(s.insert_item(&item("w5", None)).expect("insert").fresh);
        assert_eq!(s.get_item("w1").expect("get"), Some(item("w1", Some("k"))));
    }

    #[test]
    fn state_changes_only_through_the_machine() {
        let s = BotStore::in_memory_for_tests();
        s.insert_item(&item("w1", None)).expect("insert");
        assert_eq!(
            s.apply("w1", Event::Started, 200, None),
            Err(StoreError::Refused(Refusal {
                from: State::Proposed,
                event: "started"
            }))
        );
        assert_eq!(s.get_item("w1").expect("get").expect("item").state, State::Proposed);
        assert_eq!(s.apply("w1", Event::QueuedLabel, 210, None), Ok(State::Queued));
        assert_eq!(s.apply("w1", Event::Started, 220, Some("r1")), Ok(State::Planning));
        assert_eq!(
            s.apply("w1", Event::PlanReady, 230, None),
            Ok(State::WaitingForYou(Ask::Plan))
        );
        assert_eq!(s.apply("w1", Event::PlanApproved, 240, None), Ok(State::Building));
        assert_eq!(
            s.apply("w1", Event::LimitHit { resets_at: 9_000 }, 250, None),
            Ok(State::Parked(Resume::Building))
        );
        assert_eq!(s.apply("w1", Event::LimitReset, 260, None), Ok(State::Building));
        assert_eq!(
            s.apply("w1", Event::FixFailed { attempt: 2 }, 270, None),
            Ok(State::Stuck)
        );
        assert_eq!(s.apply("nope", Event::Closed, 1, None), Err(StoreError::Missing));
        let stored = s.get_item("w1").expect("get").expect("item");
        assert_eq!(stored.state, State::Stuck);
        assert_eq!(stored.updated, 270);
        let log = s.events("w1").expect("events");
        assert_eq!(log.len(), 8);
        assert_eq!(log[0].kind, EventKind::Created);
        assert_eq!(log[2].run.as_deref(), Some("r1"));
        assert_eq!(log[5].count, Some(9_000));
        assert_eq!(log[7].to, Some(State::Stuck));
    }

    #[test]
    fn tasks_keep_their_order_and_status() {
        let s = BotStore::in_memory_for_tests();
        for (i, id) in ["b", "a"].iter().enumerate() {
            s.add_task(&Task {
                item: "w1".to_string(),
                id: id.to_string(),
                title: format!("task {id}"),
                status: TaskStatus::Todo,
                order: i as u32,
            })
            .expect("add");
        }
        assert!(s.set_task_status("w1", "a", TaskStatus::Done).expect("set"));
        assert!(!s.set_task_status("w1", "zz", TaskStatus::Done).expect("set"));
        let tasks = s.list_tasks("w1").expect("list");
        assert_eq!(tasks[0].id, "b");
        assert_eq!(tasks[1].status, TaskStatus::Done);
    }

    #[test]
    fn run_events_land_in_the_item_log() {
        let s = BotStore::in_memory_for_tests();
        s.insert_item(&item("w1", None)).expect("insert");
        s.start_run(&run("r1", "k")).expect("start");
        s.end_run("r1", 2_000, Outcome::Pass).expect("end");
        s.acquire("w1", "r1", 1_000, 10).expect("lease");
        let kinds: Vec<EventKind> = s.events("w1").expect("events").iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds,
            vec![
                EventKind::Created,
                EventKind::RunStarted,
                EventKind::RunEnded,
                EventKind::LeaseAcquired
            ]
        );
    }

    #[test]
    fn migrates_a_schema_11_database() {
        let db = Connection::open_in_memory().expect("db");
        store::migrate(&db).expect("migrate");
        db.execute_batch(
            "DROP TABLE bot_instances; DROP TABLE bot_grants; DROP TABLE bot_triggers;
             DROP TABLE bot_runs; DROP TABLE work_items; DROP TABLE work_tasks;
             DROP TABLE work_leases; DROP TABLE work_events; PRAGMA user_version = 11;",
        )
        .expect("downgrade");
        db.execute(
            "INSERT INTO settings (key, value) VALUES ('keep', 'me')",
            [],
        )
        .expect("setting");
        store::migrate(&db).expect("upgrade");
        let version: i64 = db
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .expect("version");
        assert_eq!(version, 12);
        let kept: String = db
            .query_row("SELECT value FROM settings WHERE key = 'keep'", [], |r| r.get(0))
            .expect("kept");
        assert_eq!(kept, "me");
        let s = BotStore { db: Mutex::new(db) };
        s.insert_item(&item("w1", None)).expect("insert after upgrade");
        s.add_trigger(&trigger("t1", 0)).expect("trigger after upgrade");
    }
}
