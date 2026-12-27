use super::*;
use crate::outbox_rows::{positions, receipt};
use notchling_local_api::bound_identity;

impl OutboxOps {
    pub(super) fn list(&self, args: &Value) -> Result<Value, ApiError> {
        let session = args
            .get("session")
            .and_then(Value::as_str)
            .map(|s| self.key_of(s));
        let rows = self
            .store
            .list(session.as_deref())
            .map_err(|_| save_failed())?;
        let notes = lock(&self.notes).clone();
        let shown = lock(&self.shown).clone();
        let folders = lock(&self.folders).clone();
        let mut rows: Vec<Value> = rows
            .iter()
            .zip(positions(&rows))
            .map(|(row, position)| {
                wire_in(
                    row,
                    position,
                    notes.get(&row.id).map(String::as_str),
                    shown.get(&row.id).copied(),
                    folders.get(&row.id).map(String::as_str),
                    self.can_take_back(row),
                )
            })
            .collect();
        rows.extend(self.remote_rows(args.get("session").and_then(Value::as_str)));
        Ok(Value::Array(rows))
    }

    pub(super) fn mine(&self, args: &Value) -> Result<Value, ApiError> {
        let Some(session) = bound_identity()
            .filter(|who| who.verified)
            .and_then(asks::grants::row_session)
        else {
            return Ok(
                json!({"rows": [], "others": {"messages": 0, "sessions": 0}, "reason": "no_session"}),
            );
        };
        let key = self.key_of(&session);
        let all = self.store.list(None).map_err(|_| save_failed())?;
        let (own, rest): (Vec<Row>, Vec<Row>) = all.into_iter().partition(|row| row.session == key);
        let mut others: Vec<&str> = rest.iter().map(|row| row.session.as_str()).collect();
        others.sort_unstable();
        others.dedup();
        let receipts = args.get("receipts").and_then(Value::as_bool) == Some(true);
        let notes = lock(&self.notes).clone();
        let shown = lock(&self.shown).clone();
        let folders = lock(&self.folders).clone();
        let rows: Vec<Value> = own
            .iter()
            .zip(positions(&own))
            .map(|(row, position)| {
                if receipts {
                    return receipt(row);
                }
                wire_in(
                    row,
                    position,
                    notes.get(&row.id).map(String::as_str),
                    shown.get(&row.id).copied(),
                    folders.get(&row.id).map(String::as_str),
                    self.can_take_back(row),
                )
            })
            .collect();
        Ok(json!({
            "rows": rows,
            "others": {"messages": rest.len(), "sessions": others.len()},
        }))
    }

    fn remote_rows(&self, asked: Option<&str>) -> Vec<Value> {
        if asked.is_some_and(|s| Qualified::parse(s).is_none()) {
            return Vec::new();
        }
        let remote = lock(&self.remote).clone();
        remote.map_or_else(Vec::new, |remote| remote.rows(asked))
    }
}
