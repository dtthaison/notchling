use rusqlite::{params, OptionalExtension};

use super::store::{BotStore, StoreError};

pub const KEEP_MS: i64 = 7 * 86_400_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub args_sha: String,
    pub reply: String,
}

impl BotStore {
    pub fn request(
        &self,
        caller: &str,
        op: &str,
        key: &str,
    ) -> Result<Option<Request>, StoreError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT args_sha, reply FROM work_requests
                 WHERE caller = ?1 AND op = ?2 AND key = ?3",
                params![caller, op, key],
                |r| {
                    Ok(Request {
                        args_sha: r.get(0)?,
                        reply: r.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn put_request(
        &self,
        caller: &str,
        op: &str,
        key: &str,
        request: &Request,
        now: i64,
    ) -> Result<(), StoreError> {
        let db = self.lock();
        db.execute(
            "INSERT OR IGNORE INTO work_requests (caller, op, key, args_sha, reply, at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![caller, op, key, request.args_sha, request.reply, now],
        )?;
        db.execute(
            "DELETE FROM work_requests WHERE at_ms < ?1",
            params![now - KEEP_MS],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_reply_stays() {
        let store = BotStore::in_memory_for_tests();
        let first = Request {
            args_sha: "a".into(),
            reply: "{\"n\":1}".into(),
        };
        store.put_request("s", "op", "k", &first, 10).unwrap();
        let second = Request {
            args_sha: "b".into(),
            reply: "{\"n\":2}".into(),
        };
        store.put_request("s", "op", "k", &second, 11).unwrap();
        assert_eq!(store.request("s", "op", "k").unwrap(), Some(first));
        assert_eq!(store.request("s", "op", "other").unwrap(), None);
        assert_eq!(store.request("t", "op", "k").unwrap(), None);
    }

    #[test]
    fn old_rows_go() {
        let store = BotStore::in_memory_for_tests();
        let r = Request {
            args_sha: "a".into(),
            reply: "{}".into(),
        };
        store.put_request("s", "op", "old", &r, 10).unwrap();
        store
            .put_request("s", "op", "new", &r, 10 + KEEP_MS + 1)
            .unwrap();
        assert_eq!(store.request("s", "op", "old").unwrap(), None);
        assert!(store.request("s", "op", "new").unwrap().is_some());
    }
}
