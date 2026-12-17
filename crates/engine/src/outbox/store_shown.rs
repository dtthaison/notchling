use super::*;
use crate::bridge::net::crypto::sha256_hex;

fn digest_of(row: &Row) -> String {
    sha256_hex(row.text.as_bytes())
}

impl OutboxStore {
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
