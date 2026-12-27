use super::*;

impl OutboxStore {
    pub fn part(
        &self,
        own: &Row,
        others: &[Row],
        (named, until_ms): (&str, i64),
        now_ms: i64,
    ) -> Result<bool, String> {
        let mut whole = own.text.clone();
        for row in others {
            whole.push_str(JOIN);
            whole.push_str(&row.text);
        }
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let changed = tx
            .execute(
                "UPDATE outbox SET text = ?2, joined = ?3, updated_ms = ?4, attempt_ms = NULL,
                     seen_before = NULL, queued_before = NULL, anchor_file = NULL,
                     anchor_slack_ms = NULL
                 WHERE id = ?1 AND text = ?5 AND state IN ('queued', 'waiting')",
                params![own.id, own.text, i64::from(own.joined), now_ms, whole],
            )
            .map_err(db_err)?;
        if changed == 0 {
            return Ok(false);
        }
        for row in others {
            tx.execute(
                "INSERT INTO outbox (n, id, session, tool, kind, text, options, via, state, why,
                     queued_ms, updated_ms, noticed_ms, joined)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    row.n,
                    row.id,
                    row.session,
                    row.tool.as_str(),
                    row.kind.as_str(),
                    row.text,
                    row.options.as_ref().map(|options| options.to_string()),
                    row.via.as_str(),
                    row.state.as_str(),
                    row.why.and_then(Why::stored).map(Why::as_str),
                    row.queued_ms,
                    row.updated_ms,
                    row.noticed_ms,
                    i64::from(row.joined)
                ],
            )
            .map_err(db_err)?;
        }
        tx.execute(
            "UPDATE outbox SET hold_ms = ?2 WHERE id = ?1",
            params![named, until_ms],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(true)
    }
}
