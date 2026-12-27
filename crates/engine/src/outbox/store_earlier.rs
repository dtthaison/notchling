use super::*;
use crate::contract::EarlierCopy;
use crate::outbox::Earlier;
use crate::sessions::fresh::ProcessId;

pub(super) fn read(text: Option<String>) -> Option<Earlier> {
    serde_json::from_str(&text?).ok()
}

pub(super) fn text_of(earlier: Option<Earlier>) -> Option<String> {
    serde_json::to_string(&earlier?).ok()
}

pub(super) fn earlier_of(row: &Row) -> Option<Earlier> {
    let before = row.earlier.clone();
    let certain = row.unsent || row.tool.earlier_copy() == EarlierCopy::HostKnows;
    if row.state != State::Unsure || certain {
        return before;
    }
    let first = before.unwrap_or(Earlier {
        why: Why::NotFound,
        attempt_ms: row.attempt_ms,
        seen_before: row.seen_before,
        queued_before: row.queued_before,
        anchor: row.anchor.clone(),
        held_by: None,
    });
    Some(Earlier {
        why: row.why.unwrap_or(Why::NotFound),
        held_by: row.held_by,
        ..first
    })
}

fn held_text(earlier: &Earlier) -> Option<String> {
    let ProcessId { pid, start } = earlier.held_by?;
    Some(format!("{}:{pid}:{}", earlier.attempt_ms?, start?))
}

impl OutboxStore {
    pub fn forget_earlier(&self, seen: &Row) -> Result<bool, String> {
        let changed = self
            .lock()
            .execute(
                "UPDATE outbox SET earlier = NULL
                 WHERE id = ?1 AND updated_ms = ?2 AND state = ?3 AND tries = ?4",
                params![
                    seen.id,
                    seen.updated_ms,
                    seen.state.as_str(),
                    i64::from(seen.tries)
                ],
            )
            .map_err(db_err)?;
        Ok(changed > 0)
    }

    pub fn back_to_unsure(&self, seen: &Row, now_ms: i64) -> Result<bool, String> {
        let Some(earlier) = &seen.earlier else {
            return Ok(false);
        };
        let anchor = earlier.anchor.as_ref();
        self.lock()
            .execute(
                "UPDATE outbox SET attempt_ms = ?5, seen_before = ?6, queued_before = ?7,
                     anchor_file = ?8, anchor_slack_ms = ?9, held_by = ?10, hold_ms = NULL,
                     strike = 0
                 WHERE id = ?1 AND updated_ms = ?2 AND state = ?3 AND tries = ?4",
                params![
                    seen.id,
                    seen.updated_ms,
                    seen.state.as_str(),
                    i64::from(seen.tries),
                    earlier.attempt_ms,
                    earlier.seen_before,
                    earlier.queued_before,
                    anchor.and_then(|a| a.file.as_deref()),
                    anchor.map(|a| a.slack_ms),
                    held_text(earlier)
                ],
            )
            .map_err(db_err)?;
        let why = Some(earlier.why);
        self.set_state_of(seen, EDITABLE, State::Unsure, why, None, now_ms)
    }

    pub(super) fn requeue_with(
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
        let Some(row) = fetch(&tx, id)? else {
            return Ok(Change::Missing);
        };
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
                 unsent = CASE WHEN ?5 THEN 0 ELSE unsent END, earlier = ?6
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
                    afresh,
                    text_of(earlier_of(&row))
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
}
