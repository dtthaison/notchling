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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Actor {
    pub by: String,
    pub card: Option<String>,
    pub detail: Option<&'static str>,
    pub until: Option<i64>,
}

impl Actor {
    pub fn code() -> Actor {
        Actor::by("code")
    }

    pub fn by(by: &str) -> Actor {
        Actor {
            by: by.to_string(),
            card: None,
            detail: None,
            until: None,
        }
    }

    pub fn until(mut self, until: Option<i64>) -> Actor {
        self.until = until;
        self
    }

    pub fn card(mut self, card: Option<&str>) -> Actor {
        self.card = card.map(str::to_string);
        self
    }

    pub fn detail(mut self, detail: &'static str) -> Actor {
        self.detail = Some(detail);
        self
    }
}

fn default_detail(event: Event) -> Option<&'static str> {
    match event {
        Event::LimitHit { .. } => Some("limit"),
        Event::Park => Some("by_you"),
        Event::PlanApproved => Some("no_builder"),
        Event::Refused => Some("refused"),
        Event::Question => Some("question"),
        _ => None,
    }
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
    serde_json::from_str(text)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(idx, Type::Text, Box::new(e)))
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

    pub(super) fn lock(&self) -> MutexGuard<'_, Connection> {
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

    pub fn live_grants(
        &self,
        bot: &str,
        project: &str,
        now: i64,
    ) -> Result<Vec<Grant>, StoreError> {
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

    pub fn set_trigger_kind(&self, t: &Trigger) -> Result<bool, StoreError> {
        validate_trigger(t).map_err(StoreError::Trigger)?;
        let (kind, expr, tz, at, event) = match &t.kind {
            TriggerKind::Cron { expr, tz } => {
                ("cron", Some(expr.clone()), Some(tz.clone()), None, None)
            }
            TriggerKind::OneOff { at } => ("one_off", None, None, Some(*at), None),
            TriggerKind::Event { name } => ("event", None, None, None, Some(name.clone())),
            TriggerKind::Manual => ("manual", None, None, None, None),
        };
        Ok(self.lock().execute(
            "UPDATE bot_triggers SET kind = ?2, expr = ?3, tz = ?4, at_ms = ?5, event = ?6
             WHERE id = ?1",
            params![t.id, kind, expr, tz, at, event],
        )? > 0)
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
                    n: 0,
                    by: "code".to_string(),
                    card: None,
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
                        n: 0,
                        by: "code".to_string(),
                        card: None,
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

    pub fn open_runs(&self) -> Result<Vec<Run>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(&format!(
            "SELECT {} FROM bot_runs WHERE ended_ms IS NULL ORDER BY started_ms, rowid",
            Self::RUN_COLUMNS
        ))?;
        let rows = query.query_map([], Self::run_of)?;
        Ok(rows.collect::<Result<_, _>>()?)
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
        let held: Option<i64> = tx
            .query_row(
                "SELECT held FROM work_items WHERE id = ?1",
                params![item],
                |r| r.get(0),
            )
            .optional()?;
        if held.is_some_and(|h| h != 0) {
            return Err(LeaseError::Lost);
        }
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
                    n: 0,
                    by: "code".to_string(),
                    card: None,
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

    pub(super) fn log(db: &Connection, e: &LogEvent) -> rusqlite::Result<()> {
        db.execute(
            "INSERT INTO work_events (item, at_ms, kind, from_state, to_state, run, count, by, card)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                e.item,
                e.at,
                e.kind.as_str(),
                e.from.map(State::as_text),
                e.to.map(State::as_text),
                e.run,
                e.count,
                e.by,
                e.card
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
            "SELECT item, at_ms, kind, from_state, to_state, run, count, n, by, card
             FROM work_events WHERE item = ?1 ORDER BY n",
        )?;
        let rows = query.query_map(params![item], |r| {
            let from: Option<String> = r.get(3)?;
            let to: Option<String> = r.get(4)?;
            Ok(LogEvent {
                n: r.get(7)?,
                by: r.get(8)?,
                card: r.get(9)?,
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

    pub(super) const ITEM_COLUMNS: &'static str = "id, project, parent, kind, title, state, owner,
        priority, dedupe_key, links, created_ms, updated_ms, organization, origin, detail,
        COALESCE(since_ms, updated_ms), rev, seen, size, proposed_by, issue, pinned_sha, closed_ms,
        until_ms, attempt, held, spec";

    pub(super) fn item_of(r: &Row<'_>) -> rusqlite::Result<WorkItem> {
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
            organization: r.get(12)?,
            origin: r.get(13)?,
            detail: r.get(14)?,
            since: r.get(15)?,
            rev: r.get(16)?,
            seen: r.get(17)?,
            size: r.get(18)?,
            proposed_by: r.get(19)?,
            issue: r.get(20)?,
            pinned_sha: r.get(21)?,
            closed: r.get(22)?,
            until: r.get(23)?,
            attempt: r.get(24)?,
            held: r.get::<_, i64>(25)? != 0,
            spec: r.get(26)?,
        })
    }

    pub fn insert_item(&self, item: &WorkItem) -> Result<ItemInsert, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let fresh = Self::insert_in(&tx, item)?;
        tx.commit()?;
        Ok(match fresh {
            Ok(()) => ItemInsert {
                id: item.id.clone(),
                fresh: true,
            },
            Err(id) => ItemInsert { id, fresh: false },
        })
    }

    pub(super) fn insert_in(
        tx: &Connection,
        item: &WorkItem,
    ) -> Result<Result<(), String>, StoreError> {
        if let Some(key) = &item.dedupe_key {
            let earlier: Option<String> = tx
                .query_row(
                    "SELECT id FROM work_items
                     WHERE project = ?1 AND dedupe_key = ?2 AND state NOT IN ('done', 'closed')",
                    params![item.project, key],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = earlier {
                return Ok(Err(id));
            }
        }
        tx.execute(
            "INSERT INTO work_items
                 (id, project, parent, kind, title, state, owner, priority, dedupe_key, links,
                  created_ms, updated_ms, organization, origin, detail, since_ms, rev, seen, size,
                  proposed_by, issue, pinned_sha, closed_ms, until_ms, attempt, held, spec)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                     ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27)",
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
                item.updated,
                item.organization,
                item.origin,
                item.detail,
                item.since,
                item.rev,
                item.seen,
                item.size,
                item.proposed_by,
                item.issue,
                item.pinned_sha,
                item.closed,
                item.until,
                item.attempt,
                i64::from(item.held),
                item.spec
            ],
        )?;
        Self::log(
            tx,
            &LogEvent {
                n: 0,
                by: item
                    .proposed_by
                    .clone()
                    .unwrap_or_else(|| "code".to_string()),
                card: None,
                item: item.id.clone(),
                at: item.created,
                kind: EventKind::Created,
                from: None,
                to: Some(item.state),
                run: None,
                count: None,
            },
        )?;
        Ok(Ok(()))
    }

    pub fn get_item(&self, id: &str) -> Result<Option<WorkItem>, StoreError> {
        Ok(self
            .lock()
            .query_row(
                &format!(
                    "SELECT {} FROM work_items WHERE id = ?1",
                    Self::ITEM_COLUMNS
                ),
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
        let rows = query.query_map(params![project, state.map(State::as_text)], Self::item_of)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn apply(
        &self,
        id: &str,
        event: Event,
        now: i64,
        run: Option<&str>,
    ) -> Result<State, StoreError> {
        self.apply_by(id, event, now, run, &Actor::code())
    }

    pub fn apply_by(
        &self,
        id: &str,
        event: Event,
        now: i64,
        run: Option<&str>,
        actor: &Actor,
    ) -> Result<State, StoreError> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let to = Self::apply_in(&tx, id, event, now, run, actor)?;
        tx.commit()?;
        Ok(to)
    }

    pub(super) fn apply_in(
        tx: &Connection,
        id: &str,
        event: Event,
        now: i64,
        run: Option<&str>,
        actor: &Actor,
    ) -> Result<State, StoreError> {
        let text: String = tx
            .query_row(
                "SELECT state FROM work_items WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(StoreError::Missing)?;
        let from =
            State::parse(&text).ok_or_else(|| StoreError::Db(format!("unknown state {text}")))?;
        let to = machine::transition(from, event).map_err(StoreError::Refused)?;
        let detail = actor
            .detail
            .map(str::to_string)
            .or_else(|| default_detail(event).map(str::to_string));
        let until = match event {
            Event::LimitHit { resets_at } if resets_at != i64::MAX => Some(resets_at),
            Event::Park => actor.until,
            _ => None,
        };
        tx.execute(
            "UPDATE work_items SET state = ?2, updated_ms = ?3, since_ms = ?3, rev = rev + 1,
                 detail = ?4, until_ms = ?5, closed_ms = ?6 WHERE id = ?1",
            params![
                id,
                to.as_text(),
                now,
                detail,
                until,
                to.is_terminal().then_some(now)
            ],
        )?;
        let count = match event {
            Event::FixFailed { attempt } => Some(i64::from(attempt)),
            Event::LimitHit { resets_at } => Some(resets_at),
            _ => None,
        };
        Self::log(
            tx,
            &LogEvent {
                n: 0,
                by: actor.by.clone(),
                card: actor.card.clone(),
                item: id.to_string(),
                at: now,
                kind: EventKind::Transitioned,
                from: Some(from),
                to: Some(to),
                run: run.map(str::to_string),
                count,
            },
        )?;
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
#[path = "store_tests.rs"]
mod tests;
