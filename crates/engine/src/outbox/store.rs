use super::command::command_start;
use super::model::{
    new_id, Anchor, Change, InsertError, Kind, New, Row, State, Tool, Via, Why, MAX_ROWS, MAX_TEXT,
};
use super::{UNSURE_HOLD_MS, WAKE_FORGIVEN_TRIES};
use crate::store;
use crate::transcript::sent::Seen;
use crate::transcript::stored::is_blank;
use rusqlite::{params, Connection, TransactionBehavior};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

#[path = "store_shown.rs"]
mod shown;

const COLUMNS: &str = "n, id, session, tool, kind, text, options, via, state, why, clear_box, \
    queued_ms, updated_ms, attempt_ms, seen_before, queued_before, tries, next_ms, noticed_ms, \
    anchor_file, anchor_slack_ms, aside_at_ms, aside_ms, hold_ms, joined, awaited, done_from, unsent, \
    handed, held_by";

const JOIN: &str = "\n\n";

fn spoken_by(row: &Row) -> bool {
    row.options
        .as_ref()
        .is_some_and(|options| options.get("by").is_some())
}

fn typed_as_command(tool: Tool, text: &str) -> bool {
    match command_start(text) {
        Some('!') => true,
        Some(_) => tool == Tool::Claude,
        None => false,
    }
}

const EDITABLE: &[State] = &[
    State::Queued,
    State::Waiting,
    State::Box,
    State::Stopped,
    State::Gone,
];

pub struct OutboxStore {
    db: Mutex<Connection>,
}

fn db_err(e: rusqlite::Error) -> String {
    e.to_string()
}

fn column_error(index: usize, what: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        index,
        rusqlite::types::Type::Text,
        format!("unknown {what}").into(),
    )
}

fn word<T>(
    r: &rusqlite::Row<'_>,
    index: usize,
    what: &str,
    parse: fn(&str) -> Option<T>,
) -> rusqlite::Result<T> {
    let text: String = r.get(index)?;
    parse(&text).ok_or_else(|| column_error(index, what))
}

fn row_of(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    let options: Option<String> = r.get(6)?;
    let why: Option<String> = r.get(9)?;
    let tries: i64 = r.get(16)?;
    let anchor_file: Option<String> = r.get(19)?;
    let anchor_slack: Option<i64> = r.get(20)?;
    let state = word(r, 8, "state", State::parse)?;
    let unsent = r.get::<_, i64>(27)? != 0;
    Ok(Row {
        n: r.get(0)?,
        id: r.get(1)?,
        session: r.get(2)?,
        tool: word(r, 3, "tool", Tool::parse)?,
        kind: word(r, 4, "kind", Kind::parse)?,
        text: r.get(5)?,
        options: match options {
            Some(text) => {
                Some(serde_json::from_str(&text).map_err(|_| column_error(6, "options"))?)
            }
            None => None,
        },
        via: word(r, 7, "via", Via::parse)?,
        state,
        why: match why {
            Some(text) => {
                let why = Why::parse(&text).ok_or_else(|| column_error(9, "why"))?;
                Some(why.never_in(state == State::Unsure && unsent))
            }
            None => None,
        },
        clear_box: r.get::<_, i64>(10)? != 0,
        queued_ms: r.get(11)?,
        updated_ms: r.get(12)?,
        attempt_ms: r.get(13)?,
        seen_before: r.get(14)?,
        queued_before: r.get(15)?,
        tries: u32::try_from(tries).unwrap_or(0),
        next_ms: r.get(17)?,
        noticed_ms: r.get(18)?,
        anchor: anchor_slack.map(|slack_ms| Anchor {
            file: anchor_file,
            slack_ms,
        }),
        aside_at_ms: r.get(21)?,
        aside_ms: r.get(22)?,
        hold_ms: r.get(23)?,
        joined: u32::try_from(r.get::<_, i64>(24)?).unwrap_or(0),
        awaited: r.get::<_, i64>(25)? != 0,
        done_from: r
            .get::<_, Option<i64>>(26)?
            .and_then(|n| u32::try_from(n).ok()),
        unsent,
        handed: r.get::<_, i64>(28)? != 0 || tries > 0,
        held_by: shown::held_in(r.get(29)?, r.get(13)?),
    })
}

fn unmoved(row: &Row, seen: &Row) -> bool {
    row.state == seen.state && row.tries == seen.tries && row.updated_ms == seen.updated_ms
}

fn states(list: &[State]) -> String {
    list.iter()
        .map(|state| format!("'{}'", state.as_str()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn fetch(db: &Connection, id: &str) -> Result<Option<Row>, String> {
    let sql = format!("SELECT {COLUMNS} FROM outbox WHERE id = ?1");
    let mut query = db.prepare_cached(&sql).map_err(db_err)?;
    let mut rows = query.query_map([id], row_of).map_err(db_err)?;
    rows.next().transpose().map_err(db_err)
}

fn calm(db: &Connection, session: &str) -> Result<(), String> {
    db.execute(
        "UPDATE outbox SET strike = 0 WHERE session = ?1 AND strike = 1",
        [session],
    )
    .map(|_| ())
    .map_err(db_err)
}

fn select(db: &Connection, tail: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<Row>, String> {
    let sql = format!("SELECT {COLUMNS} FROM outbox {tail}");
    let mut query = db.prepare_cached(&sql).map_err(db_err)?;
    let rows = query.query_map(args, row_of).map_err(db_err)?;
    rows.collect::<Result<_, _>>().map_err(db_err)
}

impl OutboxStore {
    pub fn open(data_dir: &Path) -> Result<OutboxStore, String> {
        Ok(OutboxStore {
            db: Mutex::new(store::open(data_dir)?),
        })
    }

    pub fn in_memory_for_tests() -> OutboxStore {
        let db = Connection::open_in_memory().expect("in-memory database");
        store::migrate(&db).expect("migrate");
        OutboxStore { db: Mutex::new(db) }
    }

    pub fn run_sql_for_tests(&self, sql: &str) {
        self.lock().execute_batch(sql).expect("test sql");
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn insert(&self, new: &New, now_ms: i64) -> Result<Row, InsertError> {
        self.insert_as(new, false, now_ms)
    }

    pub fn insert_as(&self, new: &New, awaited: bool, now_ms: i64) -> Result<Row, InsertError> {
        if is_blank(&new.text) {
            return Err(InsertError::Empty);
        }
        if new.text.len() > MAX_TEXT {
            return Err(InsertError::TooLong);
        }
        let options = new.options.as_ref().map(|value| value.to_string());
        let id = new_id();
        let kind = Kind::of(new.tool, &new.text);
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| InsertError::Db(e.to_string()))?;
        let count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM outbox WHERE session = ?1",
                [&new.session],
                |r| r.get(0),
            )
            .map_err(|e| InsertError::Db(e.to_string()))?;
        if usize::try_from(count).unwrap_or(usize::MAX) >= MAX_ROWS {
            return Err(InsertError::Full);
        }
        tx.execute(
            "INSERT INTO outbox (id, session, tool, kind, text, options, via, state, clear_box, queued_ms, updated_ms, awaited)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'queued', ?8, ?9, ?9, ?10)",
            params![
                id,
                new.session,
                new.tool.as_str(),
                kind.as_str(),
                new.text,
                options,
                new.via.as_str(),
                i64::from(new.clear_box),
                now_ms,
                i64::from(awaited)
            ],
        )
        .map_err(|e| InsertError::Db(e.to_string()))?;
        let row = fetch(&tx, &id).map_err(InsertError::Db)?;
        tx.commit().map_err(|e| InsertError::Db(e.to_string()))?;
        row.ok_or_else(|| InsertError::Db("row missing after insert".to_string()))
    }

    pub fn list(&self, session: Option<&str>) -> Result<Vec<Row>, String> {
        let db = self.lock();
        match session {
            Some(session) => select(&db, "WHERE session = ?1 ORDER BY n", &[&session]),
            None => select(&db, "ORDER BY n", &[]),
        }
    }

    pub fn get(&self, id: &str) -> Result<Option<Row>, String> {
        fetch(&self.lock(), id)
    }

    pub fn head(&self, session: &str) -> Result<Option<Row>, String> {
        let db = self.lock();
        let rows = select(
            &db,
            "WHERE session = ?1 AND NOT (state = 'unsure' AND aside_ms IS NOT NULL)
             ORDER BY state NOT IN ('sending', 'in_queue', 'unsure'), n LIMIT 1",
            &[&session],
        )?;
        Ok(rows.into_iter().next())
    }

    pub fn aside(&self, session: &str) -> Result<Vec<Row>, String> {
        let db = self.lock();
        select(
            &db,
            "WHERE session = ?1 AND state = 'unsure' AND aside_ms IS NOT NULL ORDER BY n",
            &[&session],
        )
    }

    pub fn sessions(&self) -> Result<Vec<String>, String> {
        let db = self.lock();
        let mut query = db
            .prepare_cached("SELECT session FROM outbox GROUP BY session ORDER BY MIN(n)")
            .map_err(db_err)?;
        let rows = query.query_map([], |r| r.get(0)).map_err(db_err)?;
        rows.collect::<Result<_, _>>().map_err(db_err)
    }

    pub fn take(&self, id: &str, now_ms: i64) -> Result<Option<Row>, String> {
        self.take_when(id, None, now_ms)
    }

    pub fn take_unmoved(&self, seen: &Row, now_ms: i64) -> Result<Option<Row>, String> {
        self.take_when(&seen.id, Some(seen), now_ms)
    }

    fn take_when(&self, id: &str, seen: Option<&Row>, now_ms: i64) -> Result<Option<Row>, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        if seen.is_some() && fetch(&tx, id)?.as_ref() != seen {
            return Ok(None);
        }
        let changed = tx
            .execute(
                "UPDATE outbox SET state = 'sending', attempt_ms = ?2, seen_before = NULL,
                     queued_before = NULL, anchor_file = NULL, anchor_slack_ms = NULL,
                     tries = tries + 1, why = NULL, updated_ms = ?2, hold_ms = NULL, handed = 1
                 WHERE id = ?1 AND state IN ('queued', 'waiting')
                   AND (next_ms IS NULL OR next_ms <= ?2)
                   AND (hold_ms IS NULL OR hold_ms <= ?2)",
                params![id, now_ms],
            )
            .map_err(db_err)?;
        if changed == 0 {
            return Ok(None);
        }
        let row = fetch(&tx, id)?;
        tx.commit().map_err(db_err)?;
        Ok(row)
    }

    pub fn set_seen(&self, id: &str, seen: Seen) -> Result<(), String> {
        self.set_baseline(id, seen, None)
    }

    pub fn set_baseline(
        &self,
        id: &str,
        seen: Seen,
        anchor: Option<&Anchor>,
    ) -> Result<(), String> {
        let to_i64 = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        self.lock()
            .execute(
                "UPDATE outbox SET seen_before = ?2, queued_before = ?3,
                     anchor_file = ?4, anchor_slack_ms = ?5
                 WHERE id = ?1 AND state = 'sending'",
                params![
                    id,
                    to_i64(seen.taken),
                    to_i64(seen.enqueued),
                    anchor.and_then(|a| a.file.as_deref()),
                    anchor.map(|a| a.slack_ms)
                ],
            )
            .map(|_| ())
            .map_err(db_err)
    }

    pub fn set_state(
        &self,
        id: &str,
        from: &[State],
        to: State,
        why: Option<Why>,
        next_ms: Option<i64>,
        now_ms: i64,
    ) -> Result<bool, String> {
        self.move_state((id, None), from, to, why, next_ms, now_ms)
    }

    pub fn set_state_of(
        &self,
        seen: &Row,
        from: &[State],
        to: State,
        why: Option<Why>,
        next_ms: Option<i64>,
        now_ms: i64,
    ) -> Result<bool, String> {
        self.move_state(
            (seen.id.as_str(), Some(seen)),
            from,
            to,
            why,
            next_ms,
            now_ms,
        )
    }

    fn move_state(
        &self,
        (id, seen): (&str, Option<&Row>),
        from: &[State],
        to: State,
        why: Option<Why>,
        next_ms: Option<i64>,
        now_ms: i64,
    ) -> Result<bool, String> {
        let db = self.lock();
        let Some(row) = fetch(&db, id)? else {
            return Ok(false);
        };
        if !from.contains(&row.state) || seen.is_some_and(|seen| !unmoved(&row, seen)) {
            return Ok(false);
        }
        let struck: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM outbox WHERE session = ?1 AND strike = 1",
                [&row.session],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        let aside_at = (to == State::Unsure && struck == 0).then_some(now_ms + UNSURE_HOLD_MS);
        let sql = format!(
            "UPDATE outbox SET state = ?2, why = ?3, next_ms = ?4, updated_ms = ?5,
                 aside_at_ms = ?6, aside_ms = NULL,
                 strike = CASE WHEN ?2 = 'unsure' THEN 1 ELSE strike END,
                 unsent = CASE WHEN ?2 IN ('waiting', 'sending', 'queued') THEN unsent ELSE ?10 END
             WHERE id = ?1 AND state IN ({})
               AND (?7 IS NULL OR (updated_ms = ?7 AND state = ?8 AND tries = ?9))",
            states(from)
        );
        let changed = db
            .execute(
                &sql,
                params![
                    id,
                    to.as_str(),
                    why.and_then(Why::stored).map(Why::as_str),
                    next_ms,
                    now_ms,
                    aside_at,
                    seen.map(|seen| seen.updated_ms),
                    seen.map(|seen| seen.state.as_str()),
                    seen.map(|seen| i64::from(seen.tries)),
                    i64::from(why == Some(Why::Lost))
                ],
            )
            .map_err(db_err)?;
        Ok(changed > 0)
    }

    pub fn step_aside(&self, id: &str, now_ms: i64) -> Result<bool, String> {
        let changed = self
            .lock()
            .execute(
                "UPDATE outbox SET aside_ms = ?2
                 WHERE id = ?1 AND state = 'unsure' AND aside_ms IS NULL
                   AND aside_at_ms IS NOT NULL AND aside_at_ms <= ?2",
                params![id, now_ms],
            )
            .map_err(db_err)?;
        Ok(changed > 0)
    }

    pub fn step_aside_now(&self, id: &str, now_ms: i64) -> Result<bool, String> {
        let changed = self
            .lock()
            .execute(
                "UPDATE outbox SET aside_ms = ?2
                 WHERE id = ?1 AND state = 'unsure' AND aside_ms IS NULL
                   AND aside_at_ms IS NOT NULL",
                params![id, now_ms],
            )
            .map_err(db_err)?;
        Ok(changed > 0)
    }

    pub fn hold(&self, id: &str, until_ms: Option<i64>, now_ms: i64) -> Result<Change, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        if fetch(&tx, id)?.is_none() {
            return Ok(Change::Missing);
        }
        let sql = format!(
            "UPDATE outbox SET hold_ms = ?2, updated_ms = ?3 WHERE id = ?1 AND state IN ({})",
            states(EDITABLE)
        );
        let changed = tx
            .execute(&sql, params![id, until_ms, now_ms])
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(if changed > 0 {
            Change::Done
        } else {
            Change::Busy
        })
    }

    pub fn release_holds(
        &self,
        session: &str,
        now_ms: i64,
    ) -> Result<(Vec<String>, Option<i64>), String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let rows = select(
            &tx,
            "WHERE session = ?1 AND hold_ms IS NOT NULL ORDER BY n",
            &[&session],
        )?;
        let mut released = Vec::new();
        let mut next: Option<i64> = None;
        for row in rows {
            match row.hold_ms {
                Some(until) if until <= now_ms => {
                    tx.execute("UPDATE outbox SET hold_ms = NULL WHERE id = ?1", [&row.id])
                        .map_err(db_err)?;
                    released.push(row.id);
                }
                Some(until) => next = Some(next.map_or(until, |n| n.min(until))),
                None => {}
            }
        }
        tx.commit().map_err(db_err)?;
        Ok((released, next))
    }

    pub fn join_behind(&self, id: &str, now_ms: i64) -> Result<Vec<Row>, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let Some(head) = fetch(&tx, id)? else {
            return Ok(Vec::new());
        };
        if head.state != State::Sending
            || head.unsent
            || head.kind != Kind::Prompt
            || head.clear_box
            || head.awaited
            || typed_as_command(head.tool, &head.text)
            || spoken_by(&head)
            || (head.tool == Tool::Notchling && head.tries > 1)
        {
            return Ok(Vec::new());
        }
        let behind = select(
            &tx,
            "WHERE session = ?1 AND n > ?2 ORDER BY n",
            &[&head.session, &head.n],
        )?;
        let mut length = head.text.len();
        let mut gone: Vec<Row> = Vec::new();
        for row in behind {
            let untouched = match row.state {
                State::Queued => true,
                State::Waiting => matches!(row.why, Some(Why::Queue | Why::Turn | Why::Dialog)),
                _ => false,
            };
            let held = row.hold_ms.is_some_and(|until| until > now_ms);
            if !untouched
                || held
                || row.tool != head.tool
                || row.kind != Kind::Prompt
                || row.clear_box
                || row.awaited
                || typed_as_command(row.tool, &row.text)
                || row.options != head.options
                || spoken_by(&row)
                || row.handed
                || row.next_ms.is_some()
                || length + JOIN.len() + row.text.len() > MAX_TEXT
            {
                break;
            }
            length += JOIN.len() + row.text.len();
            gone.push(row);
        }
        if gone.is_empty() {
            return Ok(gone);
        }
        let mut text = head.text;
        for row in &gone {
            text.push_str(JOIN);
            text.push_str(&row.text);
            tx.execute("DELETE FROM outbox WHERE id = ?1", [&row.id])
                .map_err(db_err)?;
        }
        let count = i64::try_from(gone.len() + 1).unwrap_or(i64::MAX);
        tx.execute(
            "UPDATE outbox SET text = ?2, joined = ?3 WHERE id = ?1",
            params![id, text, count],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(gone)
    }

    pub fn edit(&self, id: &str, text: &str, now_ms: i64) -> Result<Change, String> {
        self.edit_from(id, text, None, now_ms)
    }

    pub fn edit_from(
        &self,
        id: &str,
        text: &str,
        from: Option<&str>,
        now_ms: i64,
    ) -> Result<Change, String> {
        self.edit_with(id, text, from, false, now_ms)
    }

    pub fn edit_fresh(
        &self,
        id: &str,
        text: &str,
        from: Option<&str>,
        now_ms: i64,
    ) -> Result<Change, String> {
        self.edit_with(id, text, from, true, now_ms)
    }

    fn edit_with(
        &self,
        id: &str,
        text: &str,
        from: Option<&str>,
        fresh: bool,
        now_ms: i64,
    ) -> Result<Change, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let Some(row) = fetch(&tx, id)? else {
            return Ok(Change::Missing);
        };
        if from.is_some_and(|from| from != row.text) && EDITABLE.contains(&row.state) {
            return Ok(Change::Stale);
        }
        let sql = format!(
            "UPDATE outbox SET text = ?2, kind = ?3, tries = 0, next_ms = NULL, clear_box = 0,
                 why = NULL, state = 'queued', updated_ms = ?4, hold_ms = NULL, joined = 0,
                 aside_at_ms = NULL, aside_ms = NULL, done_from = NULL, woke = 0, unsent = 0,
                 attempt_ms = NULL, seen_before = NULL, queued_before = NULL,
                 anchor_file = NULL, anchor_slack_ms = NULL,
                 handed = CASE WHEN ?5 THEN 0 ELSE handed END
             WHERE id = ?1 AND state IN ({})",
            states(EDITABLE)
        );
        let kind = Kind::of(row.tool, text);
        let changed = tx
            .execute(&sql, params![id, text, kind.as_str(), now_ms, fresh])
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(if changed > 0 {
            Change::Done
        } else {
            Change::Busy
        })
    }

    pub fn remove(&self, id: &str) -> Result<(Change, Option<Row>), String> {
        self.remove_when(id, None)
    }

    pub fn remove_when(
        &self,
        id: &str,
        only: Option<State>,
    ) -> Result<(Change, Option<Row>), String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let Some(row) = fetch(&tx, id)? else {
            return Ok((Change::Missing, None));
        };
        if only.is_some_and(|state| state != row.state) {
            return Ok((Change::Stale, None));
        }
        let changed = tx
            .execute(
                "DELETE FROM outbox WHERE id = ?1 AND state NOT IN ('sending', 'in_queue')",
                [id],
            )
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(if changed > 0 {
            (Change::Done, Some(row))
        } else {
            (Change::Busy, None)
        })
    }

    pub fn remove_unmoved(&self, seen: &Row) -> Result<Change, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let Some(row) = fetch(&tx, &seen.id)? else {
            return Ok(Change::Missing);
        };
        if !unmoved(&row, seen) || row.text != seen.text || row.options != seen.options {
            return Ok(Change::Stale);
        }
        tx.execute("DELETE FROM outbox WHERE id = ?1", [&seen.id])
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(Change::Done)
    }

    pub fn requeue(
        &self,
        id: &str,
        from: &[State],
        clear_box: bool,
        now_ms: i64,
    ) -> Result<Change, String> {
        self.requeue_with(id, from, clear_box, (None, true), now_ms)
    }

    pub fn restart(
        &self,
        id: &str,
        from: &[State],
        clear_box: bool,
        now_ms: i64,
    ) -> Result<Change, String> {
        self.requeue_with(id, from, clear_box, (Some(0), true), now_ms)
    }

    pub fn untake(
        &self,
        id: &str,
        clear_box: bool,
        tries: u32,
        now_ms: i64,
    ) -> Result<Change, String> {
        let back = (Some(tries), false);
        self.requeue_with(id, &[State::Sending], clear_box, back, now_ms)
    }

    pub fn put_back(&self, seen: &Row, clear_box: bool, now_ms: i64) -> Result<Change, String> {
        let (state, why) = match seen.state {
            State::Queued | State::Waiting => (seen.state, seen.why),
            _ => (State::Queued, None),
        };
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let Some(sending) = fetch(&tx, &seen.id)? else {
            return Ok(Change::Missing);
        };
        let based = Some(seen).filter(|seen| seen.text == sending.text);
        let anchor = based.and_then(|seen| seen.anchor.as_ref());
        let changed = tx
            .execute(
                "UPDATE outbox SET state = ?2, why = ?3, tries = ?4, attempt_ms = ?5,
                     seen_before = ?6, queued_before = ?7, anchor_file = ?8,
                     anchor_slack_ms = ?9, clear_box = ?10, next_ms = NULL, updated_ms = ?11
                 WHERE id = ?1 AND state = 'sending'",
                params![
                    seen.id,
                    state.as_str(),
                    why.and_then(Why::stored).map(Why::as_str),
                    i64::from(seen.tries),
                    based.and_then(|seen| seen.attempt_ms),
                    based.and_then(|seen| seen.seen_before),
                    based.and_then(|seen| seen.queued_before),
                    anchor.and_then(|a| a.file.as_deref()),
                    anchor.map(|a| a.slack_ms),
                    i64::from(clear_box),
                    now_ms
                ],
            )
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(match changed {
            0 => Change::Busy,
            _ => Change::Done,
        })
    }

    pub fn undo_try(&self, seen: &Row) -> Result<(), String> {
        let anchor = seen.anchor.as_ref();
        self.lock()
            .execute(
                "UPDATE outbox SET attempt_ms = ?2, seen_before = ?3, queued_before = ?4,
                     anchor_file = ?5, anchor_slack_ms = ?6
                 WHERE id = ?1 AND state = 'sending'",
                params![
                    seen.id,
                    seen.attempt_ms,
                    seen.seen_before,
                    seen.queued_before,
                    anchor.and_then(|a| a.file.as_deref()),
                    anchor.map(|a| a.slack_ms)
                ],
            )
            .map(|_| ())
            .map_err(db_err)
    }

    pub fn set_unsent(&self, id: &str, unsent: bool) -> Result<bool, String> {
        let changed = self
            .lock()
            .execute(
                "UPDATE outbox SET unsent = ?2
                 WHERE id = ?1 AND state IN ('waiting', 'sending', 'queued')",
                params![id, i64::from(unsent)],
            )
            .map_err(db_err)?;
        Ok(changed > 0)
    }

    pub fn forgive_wake(&self, id: &str) -> Result<bool, String> {
        let changed = self
            .lock()
            .execute(
                "UPDATE outbox SET done_from = done_from + 1, woke = woke + 1
                 WHERE id = ?1 AND state = 'sending'
                   AND done_from IS NOT NULL AND done_from < tries AND woke < ?2",
                params![id, WAKE_FORGIVEN_TRIES],
            )
            .map_err(db_err)?;
        Ok(changed > 0)
    }

    pub fn count_done(&self, seen: &Row, counting: bool) -> Result<Option<u32>, String> {
        let id = seen.id.as_str();
        let db = self.lock();
        let sql = if counting {
            "UPDATE outbox SET done_from = tries, woke = 0
             WHERE id = ?1 AND updated_ms = ?2 AND state = ?3 AND tries = ?4
               AND (done_from IS NULL OR done_from > tries
                    OR (state = 'queued' AND done_from != tries))"
        } else {
            "UPDATE outbox SET done_from = NULL, woke = 0
             WHERE id = ?1 AND updated_ms = ?2 AND state = ?3 AND tries = ?4
               AND done_from IS NOT NULL"
        };
        let guard = params![
            id,
            seen.updated_ms,
            seen.state.as_str(),
            i64::from(seen.tries)
        ];
        db.execute(sql, guard).map_err(db_err)?;
        Ok(fetch(&db, id)?.and_then(|row| match unmoved(&row, seen) {
            true => row.done_from,
            false => seen.done_from,
        }))
    }

    fn requeue_with(
        &self,
        id: &str,
        from: &[State],
        clear_box: bool,
        (tries, afresh): (Option<u32>, bool),
        now_ms: i64,
    ) -> Result<Change, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        if fetch(&tx, id)?.is_none() {
            return Ok(Change::Missing);
        }
        let sql = format!(
            "UPDATE outbox SET state = 'queued', clear_box = ?2, why = NULL,
                 attempt_ms = CASE WHEN ?4 IS NULL THEN attempt_ms END,
                 seen_before = CASE WHEN ?4 IS NULL THEN seen_before END,
                 queued_before = CASE WHEN ?4 IS NULL THEN queued_before END,
                 anchor_file = CASE WHEN ?4 IS NULL THEN anchor_file END,
                 anchor_slack_ms = CASE WHEN ?4 IS NULL THEN anchor_slack_ms END,
                 next_ms = NULL, updated_ms = ?3,
                 tries = COALESCE(?4, tries), aside_at_ms = NULL, aside_ms = NULL, hold_ms = NULL,
                 done_from = CASE WHEN ?5 THEN NULL ELSE done_from END,
                 woke = CASE WHEN ?5 THEN 0 ELSE woke END,
                 unsent = CASE WHEN ?5 THEN 0 ELSE unsent END
             WHERE id = ?1 AND state IN ({})",
            states(from)
        );
        let changed = tx
            .execute(
                &sql,
                params![
                    id,
                    i64::from(clear_box),
                    now_ms,
                    tries.map(i64::from),
                    afresh
                ],
            )
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(if changed > 0 {
            Change::Done
        } else {
            Change::Busy
        })
    }

    pub fn delete(&self, id: &str) -> Result<bool, String> {
        let changed = self
            .lock()
            .execute("DELETE FROM outbox WHERE id = ?1", [id])
            .map_err(db_err)?;
        Ok(changed > 0)
    }

    pub fn sent(&self, id: &str) -> Result<bool, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let session = fetch(&tx, id)?.map(|row| row.session);
        let changed = tx
            .execute("DELETE FROM outbox WHERE id = ?1", [id])
            .map_err(db_err)?;
        if let Some(session) = session {
            calm(&tx, &session)?;
        }
        tx.commit().map_err(db_err)?;
        Ok(changed > 0)
    }

    pub fn delete_unmoved(&self, seen: &Row) -> Result<bool, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let now = fetch(&tx, &seen.id)?;
        if !now.is_some_and(|now| now.unmoved_since(seen)) {
            return Ok(false);
        }
        tx.execute("DELETE FROM outbox WHERE id = ?1", [&seen.id])
            .map_err(db_err)?;
        calm(&tx, &seen.session)?;
        tx.commit().map_err(db_err)?;
        Ok(true)
    }

    pub fn discard_session(&self, session: &str) -> Result<Vec<Row>, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let rows = select(
            &tx,
            "WHERE session = ?1 AND state <> 'sending' ORDER BY n",
            &[&session],
        )?;
        tx.execute(
            "DELETE FROM outbox WHERE session = ?1 AND state <> 'sending'",
            [session],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(rows)
    }

    pub fn discard_rows(&self, ids: &[String]) -> Result<Vec<Row>, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let mut gone = Vec::new();
        for id in ids {
            let Some(row) = fetch(&tx, id)? else {
                continue;
            };
            if row.state == State::Sending {
                continue;
            }
            tx.execute("DELETE FROM outbox WHERE id = ?1", [id])
                .map_err(db_err)?;
            gone.push(row);
        }
        tx.commit().map_err(db_err)?;
        Ok(gone)
    }

    pub fn rekey(&self, from: &str, to: &str) -> Result<usize, String> {
        self.lock()
            .execute(
                "UPDATE outbox SET session = ?2 WHERE session = ?1",
                params![from, to],
            )
            .map_err(db_err)
    }

    pub fn unnoticed_before(&self, queued_before_ms: i64) -> Result<Vec<Row>, String> {
        let db = self.lock();
        select(
            &db,
            "WHERE queued_ms < ?1 AND noticed_ms IS NULL ORDER BY n",
            &[&queued_before_ms],
        )
    }

    pub fn mark_noticed(&self, ids: &[String], now_ms: i64) -> Result<(), String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        for id in ids {
            tx.execute(
                "UPDATE outbox SET noticed_ms = ?2 WHERE id = ?1",
                params![id, now_ms],
            )
            .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)
    }

    pub fn sending(&self) -> Result<Vec<Row>, String> {
        let db = self.lock();
        select(&db, "WHERE state = 'sending' ORDER BY n", &[])
    }
}
