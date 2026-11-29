use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use super::dedupe;
use super::machine::State;
use super::model::{EventKind, LogEvent, WorkItem};
use super::notes::DAY_MS;
use super::store::{BotStore, StoreError};

pub const PER_RUN: i64 = 3;
pub const PER_BOT_DAY: i64 = 5;
pub const OPEN_PROPOSED: i64 = 20;
pub const PER_SESSION_HOUR: i64 = 10;
pub const UNVERIFIED_HOUR: i64 = 3;
pub const CHILDREN: i64 = 6;
pub const QUIET_DAYS: i64 = 90;
const HOUR_MS: i64 = 3_600_000;

pub struct Proposal<'a> {
    pub project: &'a str,
    pub organization: &'a str,
    pub kind: &'a str,
    pub title: &'a str,
    pub why: Option<&'a str>,
    pub paths: &'a [String],
    pub links: &'a [(String, String)],
    pub subject: Option<(&'a str, &'a str)>,
    pub parent: Option<&'a str>,
    pub by: &'a str,
    pub origin: &'a str,
    pub run: Option<&'a str>,
    pub bot: Option<&'a str>,
    pub session: Option<&'a str>,
    pub unverified: bool,
    pub now: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proposed {
    Created { id: String, key: String },
    Duplicate { id: String, key: String, seen: i64 },
    Quiet { id: String, key: String },
    Counted { key: String },
    Capped { reason: &'static str },
}

fn used(tx: &Connection, who: &str, kind: &str, bucket: i64) -> rusqlite::Result<i64> {
    Ok(tx
        .query_row(
            "SELECT used FROM bot_quota WHERE who = ?1 AND day = ?2 AND kind = ?3",
            params![who, bucket, kind],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0))
}

fn add(tx: &Connection, who: &str, kind: &str, bucket: i64) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO bot_quota (who, day, kind, used) VALUES (?1, ?2, ?3, 1)
         ON CONFLICT(who, day, kind) DO UPDATE SET used = used + 1",
        params![who, bucket, kind],
    )?;
    tx.execute(
        "DELETE FROM bot_quota WHERE who = ?1 AND kind = ?2 AND day < ?3",
        params![who, kind, bucket],
    )?;
    Ok(())
}

struct Bucket {
    who: String,
    kind: &'static str,
    index: i64,
    cap: i64,
    reason: &'static str,
}

fn buckets(p: &Proposal<'_>) -> Vec<Bucket> {
    let day = p.now.div_euclid(DAY_MS);
    let hour = p.now.div_euclid(HOUR_MS);
    let mut out = Vec::new();
    if let Some(run) = p.run {
        out.push(Bucket {
            who: format!("run:{run}"),
            kind: "propose.run",
            index: day,
            cap: PER_RUN,
            reason: "per_run",
        });
    }
    if let Some(bot) = p.bot {
        out.push(Bucket {
            who: format!("bot:{bot}:{}", p.project),
            kind: "propose.day",
            index: day,
            cap: PER_BOT_DAY,
            reason: "per_bot_day",
        });
    }
    if let Some(session) = p.session {
        out.push(Bucket {
            who: format!("session:{session}"),
            kind: "propose.hour",
            index: hour,
            cap: PER_SESSION_HOUR,
            reason: "per_session_hour",
        });
    }
    if p.unverified {
        out.push(Bucket {
            who: "unverified".to_string(),
            kind: "propose.hour",
            index: hour,
            cap: UNVERIFIED_HOUR,
            reason: "unverified_hour",
        });
    }
    out
}

impl BotStore {
    pub fn propose(&self, p: &Proposal<'_>) -> Result<Proposed, StoreError> {
        let key = dedupe::key_of(p.subject, p.title, p.paths);
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let open: Option<(String, i64)> = tx
            .query_row(
                "SELECT id, seen FROM work_items
                 WHERE project = ?1 AND dedupe_key = ?2 AND state NOT IN ('done', 'closed')",
                params![p.project, key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((id, seen)) = open {
            let seen = seen + 1;
            tx.execute(
                "UPDATE work_items SET seen = ?2, updated_ms = ?3, rev = rev + 1 WHERE id = ?1",
                params![id, seen, p.now],
            )?;
            let mut added = 0;
            for (kind, reference) in p.links {
                if Self::link_in(&tx, &id, kind, reference, p.now)? {
                    added += 1;
                }
            }
            Self::log(
                &tx,
                &LogEvent {
                    n: 0,
                    by: p.by.to_string(),
                    card: None,
                    device: None,
                    item: id.clone(),
                    at: p.now,
                    kind: EventKind::Seen,
                    from: None,
                    to: None,
                    run: p.run.map(str::to_string),
                    count: Some(seen),
                },
            )?;
            if added > 0 {
                Self::log(
                    &tx,
                    &LogEvent {
                        n: 0,
                        by: p.by.to_string(),
                        card: None,
                        device: None,
                        item: id.clone(),
                        at: p.now,
                        kind: EventKind::Linked,
                        from: None,
                        to: None,
                        run: None,
                        count: Some(added),
                    },
                )?;
            }
            tx.commit()?;
            return Ok(Proposed::Duplicate { id, key, seen });
        }
        let rejected: Option<String> = tx
            .query_row(
                "SELECT id FROM work_items
                 WHERE project = ?1 AND dedupe_key = ?2 AND state = 'closed'
                   AND detail = 'rejected' AND closed_ms > ?3
                 ORDER BY closed_ms DESC LIMIT 1",
                params![p.project, key, p.now - QUIET_DAYS * DAY_MS],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = rejected {
            return Ok(Proposed::Quiet { id, key });
        }
        if let Some(parent) = p.parent {
            let found: Option<Option<String>> = tx
                .query_row(
                    "SELECT parent FROM work_items WHERE id = ?1 AND project = ?2",
                    params![parent, p.project],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(grand) = found else {
                return Err(StoreError::Missing);
            };
            if grand.is_some() {
                return Ok(Proposed::Capped { reason: "depth" });
            }
            let kids: i64 = tx.query_row(
                "SELECT COUNT(*) FROM work_items WHERE parent = ?1",
                params![parent],
                |r| r.get(0),
            )?;
            if kids >= CHILDREN {
                return Ok(Proposed::Capped { reason: "children" });
            }
        }
        let waiting: i64 = tx.query_row(
            "SELECT COUNT(*) FROM work_items WHERE project = ?1 AND state = 'proposed'",
            params![p.project],
            |r| r.get(0),
        )?;
        if waiting >= OPEN_PROPOSED {
            add(
                &tx,
                &format!("project:{}", p.project),
                "propose.counted",
                p.now.div_euclid(DAY_MS),
            )?;
            tx.commit()?;
            return Ok(Proposed::Counted { key });
        }
        let wanted = buckets(p);
        for b in &wanted {
            if used(&tx, &b.who, b.kind, b.index)? >= b.cap {
                return Ok(Proposed::Capped { reason: b.reason });
            }
        }
        for b in &wanted {
            add(&tx, &b.who, b.kind, b.index)?;
        }
        let id = dedupe::item_id(p.project, &key, p.now);
        let mut item = WorkItem::new(&id, p.project, p.kind, p.title, p.now);
        item.parent = p.parent.map(str::to_string);
        item.dedupe_key = Some(key.clone());
        item.organization = p.organization.to_string();
        item.origin = p.origin.to_string();
        item.proposed_by = Some(p.by.to_string());
        item.state = State::Proposed;
        if Self::insert_in(&tx, &item)?.is_err() {
            return Ok(Proposed::Capped {
                reason: "duplicate",
            });
        }
        if let Some(why) = p.why {
            tx.execute(
                "INSERT INTO work_notes (item, at_ms, kind, by, text) VALUES (?1, ?2, 'why', ?3, ?4)",
                params![id, p.now, p.by, why],
            )?;
        }
        for (kind, reference) in p.links {
            Self::link_in(&tx, &id, kind, reference, p.now)?;
        }
        tx.commit()?;
        Ok(Proposed::Created { id, key })
    }

    pub fn counted_proposals(&self, project: &str, now: i64) -> Result<i64, StoreError> {
        Ok(used(
            &self.lock(),
            &format!("project:{project}"),
            "propose.counted",
            now.div_euclid(DAY_MS),
        )?)
    }
}

#[cfg(test)]
#[path = "propose_tests.rs"]
mod tests;
