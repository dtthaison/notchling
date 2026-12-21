use rusqlite::{params, OptionalExtension, Row, TransactionBehavior};

use super::model::{EventKind, Lease, LogEvent};
use super::store::{BotStore, LeaseError, StoreError};

impl BotStore {
    pub(super) fn lease_of(r: &Row<'_>) -> rusqlite::Result<Lease> {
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
                    device: None,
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
}
