use super::{db_err, OutboxStore};
use rusqlite::{params, OptionalExtension};

const KEY: &str = "outbox.stopped:";
const KEPT_MS: i64 = 90 * 86_400_000;

impl OutboxStore {
    pub fn note_stop(&self, session: &str, now_ms: i64) -> Result<(), String> {
        let db = self.lock();
        db.execute(
            "DELETE FROM meta WHERE substr(key, 1, length(?1)) = ?1
             AND CAST(value AS INTEGER) < ?2",
            params![KEY, now_ms - KEPT_MS],
        )
        .map_err(db_err)?;
        db.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![format!("{KEY}{session}"), now_ms.to_string()],
        )
        .map(|_| ())
        .map_err(db_err)
    }

    pub fn stop_noted(&self, session: &str) -> Result<Option<i64>, String> {
        self.lock()
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM meta WHERE key = ?1",
                [format!("{KEY}{session}")],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_err)
    }

    pub fn forget_stop(&self, session: &str, until_ms: i64) -> Result<(), String> {
        self.lock()
            .execute(
                "DELETE FROM meta WHERE key = ?1 AND CAST(value AS INTEGER) <= ?2",
                params![format!("{KEY}{session}"), until_ms],
            )
            .map(|_| ())
            .map_err(db_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_is_noted_per_session_and_forgotten_after_ninety_days() {
        let store = OutboxStore::in_memory_for_tests();
        store.note_stop("one", 1_000).unwrap();
        assert_eq!(store.stop_noted("one"), Ok(Some(1_000)));
        assert_eq!(store.stop_noted("two"), Ok(None));
        store.note_stop("one", 2_000).unwrap();
        store.note_stop("two", 2_000 + KEPT_MS).unwrap();
        assert_eq!(store.stop_noted("one"), Ok(Some(2_000)));
        store.note_stop("two", 2_001 + KEPT_MS).unwrap();
        assert_eq!(store.stop_noted("one"), Ok(None));
        assert_eq!(store.stop_noted("two"), Ok(Some(2_001 + KEPT_MS)));
    }

    #[test]
    fn a_stop_is_forgotten_only_up_to_the_moment_it_was_answered() {
        let store = OutboxStore::in_memory_for_tests();
        store.note_stop("one", 1_000).unwrap();
        store.note_stop("two", 1_000).unwrap();
        store.forget_stop("one", 999).unwrap();
        assert_eq!(store.stop_noted("one"), Ok(Some(1_000)), "a newer stop");
        store.forget_stop("one", 1_000).unwrap();
        assert_eq!(store.stop_noted("one"), Ok(None));
        assert_eq!(store.stop_noted("two"), Ok(Some(1_000)), "another session");
    }
}
