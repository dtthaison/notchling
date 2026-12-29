use super::{db_err, OutboxStore};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

const KEY: &str = "outbox.stopped:";
const STOP_KEY: &str = "session.stop:";
const STOP_SEQ_KEY: &str = "session.stop.seq";
const KEPT_MS: i64 = 90 * 86_400_000;
const KEEP_STOPS: usize = 500;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StopBy {
    User {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via: Option<String>,
    },
    Agent {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
    },
    Bot {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    Notchling {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopRecord {
    pub at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    #[serde(default)]
    pub by: StopBy,
}

impl StopRecord {
    pub fn stop_id(&self) -> String {
        let suffix = self.seq.map_or_else(String::new, |n| format!("#{n}"));
        if self.by == StopBy::Unknown {
            format!("unknown {}{suffix}", self.at_ms)
        } else {
            format!("at {}{suffix}", self.at_ms)
        }
    }
}

fn decode_stop(raw: &str) -> StopRecord {
    if let Ok(record) = serde_json::from_str::<StopRecord>(raw) {
        return record;
    }
    let at_ms = raw.trim().parse::<i64>().unwrap_or(0);
    StopRecord {
        at_ms,
        seq: None,
        by: StopBy::Unknown,
    }
}

fn order_key(raw: &str) -> (i64, u64) {
    let rec = decode_stop(raw);
    (rec.at_ms, rec.seq.unwrap_or(0))
}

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

    pub fn record_stop(
        &self,
        session: &str,
        now_ms: i64,
        by: StopBy,
    ) -> Result<StopRecord, String> {
        let db = self.lock();
        let next_seq: u64 = db
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [STOP_SEQ_KEY],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(db_err)?
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
            .saturating_add(1);
        let record = StopRecord {
            at_ms: now_ms,
            seq: Some(next_seq),
            by,
        };
        let encoded = serde_json::to_string(&record).map_err(|e| e.to_string())?;
        db.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![STOP_SEQ_KEY, next_seq.to_string()],
        )
        .map_err(db_err)?;
        db.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![format!("{STOP_KEY}{session}"), encoded],
        )
        .map_err(db_err)?;
        let mut stmt = db
            .prepare("SELECT key, value FROM meta WHERE substr(key, 1, length(?1)) = ?1")
            .map_err(db_err)?;
        let mut rows: Vec<(String, String)> = stmt
            .query_map([STOP_KEY], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        drop(stmt);
        let cutoff = now_ms - KEPT_MS;
        let mut drop_keys: Vec<String> = Vec::new();
        rows.retain(|(key, value)| {
            if order_key(value).0 < cutoff {
                drop_keys.push(key.clone());
                false
            } else {
                true
            }
        });
        if rows.len() > KEEP_STOPS {
            rows.sort_by_key(|(_, value)| order_key(value));
            let excess = rows.len() - KEEP_STOPS;
            for (key, _) in rows.into_iter().take(excess) {
                drop_keys.push(key);
            }
        }
        for key in drop_keys {
            db.execute("DELETE FROM meta WHERE key = ?1", [key])
                .map_err(db_err)?;
        }
        Ok(record)
    }

    pub fn stop_record(&self, session: &str) -> Result<Option<StopRecord>, String> {
        let db = self.lock();
        let current: Option<String> = db
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [format!("{STOP_KEY}{session}")],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_err)?;
        if let Some(raw) = current {
            return Ok(Some(decode_stop(&raw)));
        }
        let legacy: Option<String> = db
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [format!("{KEY}{session}")],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_err)?;
        Ok(legacy.map(|raw| StopRecord {
            at_ms: raw.trim().parse::<i64>().unwrap_or(0),
            seq: None,
            by: StopBy::Unknown,
        }))
    }

    pub fn clear_stop(&self, session: &str) -> Result<(), String> {
        let db = self.lock();
        db.execute(
            "DELETE FROM meta WHERE key = ?1 OR key = ?2",
            params![format!("{STOP_KEY}{session}"), format!("{KEY}{session}")],
        )
        .map(|_| ())
        .map_err(db_err)
    }

    pub fn restore_stop(&self, session: &str, previous: Option<&StopRecord>) -> Result<(), String> {
        let db = self.lock();
        let key = format!("{STOP_KEY}{session}");
        match previous {
            Some(record) => {
                let encoded = serde_json::to_string(record).map_err(|e| e.to_string())?;
                db.execute(
                    "INSERT INTO meta (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![key, encoded],
                )
                .map(|_| ())
                .map_err(db_err)
            }
            None => db
                .execute("DELETE FROM meta WHERE key = ?1", [key])
                .map(|_| ())
                .map_err(db_err),
        }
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

    #[test]
    fn stop_records_round_trip_every_stopper_and_survive_reopen() {
        let dir = std::env::temp_dir().join(format!(
            "nl-stop-rec-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let store = OutboxStore::open(&dir).unwrap();
        let cases = [
            (
                "user-app",
                StopBy::User {
                    via: Some("app".into()),
                },
            ),
            (
                "user-phone",
                StopBy::User {
                    via: Some("phone".into()),
                },
            ),
            (
                "user-cli",
                StopBy::User {
                    via: Some("cli".into()),
                },
            ),
            ("user-plain", StopBy::User { via: None }),
            (
                "agent-parent",
                StopBy::Agent {
                    session: Some("parent".into()),
                },
            ),
            (
                "bot-run",
                StopBy::Bot {
                    name: Some("reviewer".into()),
                },
            ),
            (
                "notchling",
                StopBy::Notchling {
                    why: Some("move".into()),
                },
            ),
        ];
        for (i, (id, by)) in cases.iter().enumerate() {
            let saved = store
                .record_stop(id, 10_000 + i as i64, by.clone())
                .unwrap();
            assert_eq!(saved.by, *by, "{id}");
            assert!(saved.seq.is_some(), "{id}");
        }
        drop(store);
        let again = OutboxStore::open(&dir).unwrap();
        for (i, (id, by)) in cases.iter().enumerate() {
            let got = again.stop_record(id).unwrap().expect(id);
            assert_eq!(got.at_ms, 10_000 + i as i64, "{id}");
            assert_eq!(got.by, *by, "{id}");
            assert!(got.stop_id().starts_with("at "), "{id}: {}", got.stop_id());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_corrupt_and_future_stop_rows_load_as_unknown() {
        let store = OutboxStore::in_memory_for_tests();
        store.note_stop("legacy-outbox", 5_000).unwrap();
        let legacy = store.stop_record("legacy-outbox").unwrap().unwrap();
        assert_eq!(legacy.by, StopBy::Unknown);
        assert_eq!(legacy.at_ms, 5_000);
        assert!(!legacy.stop_id().starts_with("at "));
        {
            let db = store.lock();
            db.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)",
                params!["session.stop:legacy-int", "6000"],
            )
            .unwrap();
            db.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)",
                params![
                    "session.stop:future-kind",
                    r#"{"at_ms":7000,"seq":9,"by":{"kind":"mars"}}"#
                ],
            )
            .unwrap();
            db.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)",
                params!["session.stop:corrupt", "{half"],
            )
            .unwrap();
        }
        for id in ["legacy-int", "future-kind", "corrupt"] {
            let rec = store.stop_record(id).unwrap().expect(id);
            assert_eq!(rec.by, StopBy::Unknown, "{id}");
            assert!(!rec.stop_id().starts_with("at "), "{id}: {}", rec.stop_id());
        }
    }

    #[test]
    fn clear_and_restop_in_the_same_millisecond_changes_stop_id() {
        let store = OutboxStore::in_memory_for_tests();
        let first = store
            .record_stop(
                "codex:1",
                1_000,
                StopBy::Agent {
                    session: Some("parent".into()),
                },
            )
            .unwrap();
        store.clear_stop("codex:1").unwrap();
        assert_eq!(store.stop_record("codex:1").unwrap(), None);
        let second = store
            .record_stop(
                "codex:1",
                1_000,
                StopBy::User {
                    via: Some("app".into()),
                },
            )
            .unwrap();
        assert_ne!(first.stop_id(), second.stop_id());
        store.restore_stop("codex:1", Some(&first)).unwrap();
        assert_eq!(store.stop_record("codex:1").unwrap(), Some(first));
        store.restore_stop("codex:1", None).unwrap();
        assert_eq!(store.stop_record("codex:1").unwrap(), None);
    }

    #[test]
    fn stop_records_stay_bounded_by_age_and_count() {
        let store = OutboxStore::in_memory_for_tests();
        let old = store
            .record_stop("old", 1_000, StopBy::User { via: None })
            .unwrap();
        assert_eq!(old.at_ms, 1_000);
        let now = 2_000 + KEPT_MS;
        store
            .record_stop("fresh", now, StopBy::User { via: None })
            .unwrap();
        assert_eq!(store.stop_record("old").unwrap(), None);
        assert!(store.stop_record("fresh").unwrap().is_some());
        for i in 0..(KEEP_STOPS + 25) {
            store
                .record_stop(
                    &format!("s-{i}"),
                    now + i as i64,
                    StopBy::User { via: None },
                )
                .unwrap();
        }
        assert_eq!(store.stop_record("fresh").unwrap(), None);
        assert_eq!(store.stop_record("s-0").unwrap(), None);
        assert!(store
            .stop_record(&format!("s-{}", KEEP_STOPS + 24))
            .unwrap()
            .is_some());
    }
}
