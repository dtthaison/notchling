use super::*;
use crate::bridge::net::crypto::sha256_hex;
use crate::sessions::fresh::ProcessId;

fn digest_of(row: &Row) -> String {
    sha256_hex(row.text.as_bytes())
}

pub(super) fn held_in(text: Option<String>, attempt_ms: Option<i64>) -> Option<ProcessId> {
    let text = text?;
    let mut parts = text.split(':');
    let attempt: i64 = parts.next()?.parse().ok()?;
    let pid = parts.next()?.parse().ok()?;
    let start = parts.next()?.parse().ok()?;
    (attempt_ms == Some(attempt)).then_some(ProcessId {
        pid,
        start: Some(start),
    })
}

impl OutboxStore {
    pub fn set_held_by(&self, taken: &Row, process: ProcessId) -> Result<bool, String> {
        let Some((attempt, start)) = taken.attempt_ms.zip(process.start) else {
            return Ok(false);
        };
        let held = format!("{attempt}:{}:{start}", process.pid);
        let changed = self
            .lock()
            .execute(
                "UPDATE outbox SET held_by = ?2
                 WHERE id = ?1 AND state = 'sending' AND attempt_ms = ?3",
                params![taken.id, held, attempt],
            )
            .map_err(db_err)?;
        Ok(changed > 0)
    }

    pub fn remove_shown(&self, id: &str, digest: &str) -> Result<(Change, Option<Row>), String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let Some(row) = fetch(&tx, id)? else {
            return Ok((Change::Missing, None));
        };
        if digest_of(&row) != digest {
            return Ok((Change::Stale, None));
        }
        let changed = tx
            .execute(
                "DELETE FROM outbox WHERE id = ?1 AND state NOT IN ('sending', 'in_queue')
                   AND (earlier IS NULL OR state = 'unsure')",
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

    pub fn remove_words(&self, id: &str, words: &str) -> Result<(Change, Option<Row>), String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let Some(row) = fetch(&tx, id)? else {
            return Ok((Change::Missing, None));
        };
        if matches!(row.state, State::Sending | State::InQueue) || row.copy_may_be_in() {
            return Ok((Change::Busy, None));
        }
        if row.text != words {
            return Ok((Change::Stale, None));
        }
        tx.execute("DELETE FROM outbox WHERE id = ?1", [id])
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok((Change::Done, Some(row)))
    }

    pub fn hold_shown(
        &self,
        id: &str,
        digest: &str,
        until_ms: Option<i64>,
        now_ms: i64,
    ) -> Result<Change, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let Some(row) = fetch(&tx, id)? else {
            return Ok(Change::Missing);
        };
        if digest_of(&row) != digest {
            return Ok(Change::Stale);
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

    pub fn requeue_shown(
        &self,
        id: &str,
        digest: &str,
        from: State,
        clear_box: bool,
        now_ms: i64,
    ) -> Result<Change, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let Some(row) = fetch(&tx, id)? else {
            return Ok(Change::Missing);
        };
        if digest_of(&row) != digest || row.state != from {
            return Ok(Change::Stale);
        }
        let changed = tx
            .execute(
                "UPDATE outbox SET state = 'queued', clear_box = ?2, why = NULL,
                     next_ms = NULL, updated_ms = ?3,
                     aside_at_ms = NULL, aside_ms = NULL, hold_ms = NULL,
                     done_from = NULL, woke = 0, unsent = 0, earlier = ?5
                 WHERE id = ?1 AND state = ?4",
                params![
                    id,
                    i64::from(clear_box),
                    now_ms,
                    from.as_str(),
                    earlier::text_of(earlier::earlier_of(&row))
                ],
            )
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(if changed > 0 {
            Change::Done
        } else {
            Change::Stale
        })
    }

    pub fn take_back(&self, id: &str, now_ms: i64) -> Result<bool, String> {
        let why = Why::TakenBack.stored().map(Why::as_str);
        let changed = self
            .lock()
            .execute(
                "UPDATE outbox SET state = 'unsure', why = ?2, unsent = 1, next_ms = NULL,
                     updated_ms = ?3, aside_at_ms = NULL, aside_ms = ?3
                 WHERE id = ?1 AND state = 'sending'",
                params![id, why, now_ms],
            )
            .map_err(db_err)?;
        Ok(changed > 0)
    }

    pub fn forget_by(&self, id: &str) -> Result<(), String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let Some(row) = fetch(&tx, id)? else {
            return Ok(());
        };
        let marked = |o: &serde_json::Value| o.get("by").is_some() || o.get("grant").is_some();
        let Some(mut options) = row.options.filter(marked) else {
            return Ok(());
        };
        if let Some(map) = options.as_object_mut() {
            map.remove("by");
            map.remove("grant");
        }
        let kept = options
            .as_object()
            .filter(|map| !map.is_empty())
            .map(|_| options.to_string());
        tx.execute(
            "UPDATE outbox SET options = ?2 WHERE id = ?1",
            params![id, kept],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(())
    }

    pub fn set_grant(&self, id: &str, grant: &str) -> Result<(), String> {
        self.lock()
            .execute(
                "UPDATE outbox SET options = json_set(COALESCE(options, '{}'), '$.grant', ?2)
                 WHERE id = ?1",
                params![id, grant],
            )
            .map(|_| ())
            .map_err(db_err)
    }

    pub fn discard_shown(
        &self,
        session: &str,
        shown: &[(String, String)],
    ) -> Result<Option<Vec<Row>>, String> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let rows = select(
            &tx,
            "WHERE session = ?1 AND state <> 'sending' ORDER BY n",
            &[&session],
        )?;
        let now: Vec<(String, String)> = rows
            .iter()
            .map(|row| (row.id.clone(), digest_of(row)))
            .collect();
        if now != shown {
            return Ok(None);
        }
        for row in &rows {
            tx.execute("DELETE FROM outbox WHERE id = ?1", [&row.id])
                .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)?;
        Ok(Some(rows))
    }
}
