use super::{db_err, OutboxStore};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};

const KEY: &str = "outbox.stopped:";
const STOP_KEY: &str = "session.stop:";
const STOP_SEQ_KEY: &str = "session.stop.seq";
const KEPT_MS: i64 = 90 * 86_400_000;
const KEEP_STOPS: usize = 500;
const KEEP_FAILED_STOPS: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopBefore {
    Seq(Option<u64>),
    Failed(u64),
}

#[derive(Default)]
pub(super) struct FailedStops {
    next: u64,
    entries: VecDeque<(String, u64)>,
}

impl FailedStops {
    fn note(&mut self, session: &str) -> u64 {
        self.entries.retain(|(id, _)| id != session);
        self.next = self.next.saturating_add(1);
        let gen = self.next;
        self.entries.push_back((session.to_string(), gen));
        while self.entries.len() > KEEP_FAILED_STOPS {
            self.entries.pop_front();
        }
        gen
    }

    fn get(&self, session: &str) -> Option<u64> {
        self.entries
            .iter()
            .find(|(id, _)| id == session)
            .map(|(_, gen)| *gen)
    }

    fn clear(&mut self, session: &str) {
        self.entries.retain(|(id, _)| id != session);
    }

    fn clear_if(&mut self, session: &str, gen: u64) -> bool {
        if self.get(session) == Some(gen) {
            self.clear(session);
            true
        } else {
            false
        }
    }
}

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

fn is_user_stop(record: &StopRecord) -> bool {
    matches!(record.by, StopBy::User { .. })
}

fn stop_session_of(key: &str) -> &str {
    key.strip_prefix(STOP_KEY).unwrap_or(key)
}

fn read_stops(db: &rusqlite::Connection) -> Result<Vec<(String, StopRecord)>, String> {
    let mut stmt = db
        .prepare("SELECT key, value FROM meta WHERE substr(key, 1, length(?1)) = ?1")
        .map_err(db_err)?;
    let rows: Vec<(String, String)> = stmt
        .query_map([STOP_KEY], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(db_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|(key, value)| (key, decode_stop(&value)))
        .collect())
}

fn prune_stops(
    db: &rusqlite::Connection,
    cutoff: i64,
    listed: &HashSet<String>,
) -> Result<(), String> {
    let parsed = read_stops(db)?;
    let protected =
        |key: &str, rec: &StopRecord| is_user_stop(rec) && listed.contains(stop_session_of(key));
    let mut drop_keys: Vec<String> = Vec::new();
    let mut kept: Vec<(String, StopRecord)> = Vec::new();
    for (key, rec) in parsed {
        if rec.at_ms < cutoff && !protected(&key, &rec) {
            drop_keys.push(key);
        } else {
            kept.push((key, rec));
        }
    }
    if kept.len() > KEEP_STOPS {
        let excess = kept.len() - KEEP_STOPS;
        let mut droppable: Vec<(String, bool, i64, u64)> = kept
            .into_iter()
            .filter(|(key, rec)| !protected(key, rec))
            .map(|(key, rec)| (key, is_user_stop(&rec), rec.at_ms, rec.seq.unwrap_or(0)))
            .collect();
        droppable.sort_by_key(|(_, user, at_ms, seq)| (*user, *at_ms, *seq));
        for (key, _, _, _) in droppable.into_iter().take(excess) {
            drop_keys.push(key);
        }
    }
    for key in drop_keys {
        db.execute("DELETE FROM meta WHERE key = ?1", [key])
            .map_err(db_err)?;
    }
    Ok(())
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

    fn failed_stops_lock(&self) -> std::sync::MutexGuard<'_, FailedStops> {
        self.failed_stops.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn note_failed_stop(&self, session: &str) {
        self.failed_stops_lock().note(session);
    }

    pub fn record_stop(
        &self,
        session: &str,
        now_ms: i64,
        by: StopBy,
    ) -> Result<StopRecord, String> {
        self.record_stop_keeping(session, now_ms, by, HashSet::new)
    }

    pub fn record_stop_keeping(
        &self,
        session: &str,
        now_ms: i64,
        by: StopBy,
        listed: impl FnOnce() -> HashSet<String>,
    ) -> Result<StopRecord, String> {
        let cutoff = now_ms - KEPT_MS;
        let (record, need_listed) = {
            let db = self.lock();
            let write = (|| -> Result<StopRecord, String> {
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
                Ok(record)
            })();
            let record = match write {
                Ok(record) => {
                    self.failed_stops_lock().clear(session);
                    record
                }
                Err(err) => {
                    self.failed_stops_lock().note(session);
                    return Err(err);
                }
            };
            let need_listed = read_stops(&db).is_ok_and(|parsed| {
                parsed.len() > KEEP_STOPS
                    || parsed
                        .iter()
                        .any(|(_, rec)| rec.at_ms < cutoff && is_user_stop(rec))
            });
            (record, need_listed)
        };
        if need_listed {
            let listed = listed();
            let db = self.lock();
            let _ = prune_stops(&db, cutoff, &listed);
        }
        Ok(record)
    }

    pub fn stop_record(&self, session: &str) -> Result<Option<StopRecord>, String> {
        let db = self.lock();
        if self.failed_stops_lock().get(session).is_some() {
            return Err("stop record write failed".to_string());
        }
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

    pub fn stop_before(&self, session: &str) -> Result<StopBefore, String> {
        let db = self.lock();
        if let Some(gen) = self.failed_stops_lock().get(session) {
            return Ok(StopBefore::Failed(gen));
        }
        let current: Option<String> = db
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [format!("{STOP_KEY}{session}")],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_err)?;
        Ok(StopBefore::Seq(
            current.and_then(|raw| decode_stop(&raw).seq),
        ))
    }

    pub fn clear_stop(&self, session: &str) -> Result<(), String> {
        let db = self.lock();
        db.execute(
            "DELETE FROM meta WHERE key = ?1",
            [format!("{STOP_KEY}{session}")],
        )
        .map_err(db_err)?;
        self.failed_stops_lock().clear(session);
        Ok(())
    }

    pub fn clear_stop_if(
        &self,
        session: &str,
        before: Option<Option<u64>>,
        agent_session: Option<&str>,
    ) -> Result<bool, String> {
        let Some(before_seq) = before else {
            return Ok(false);
        };
        self.clear_stop_before(session, StopBefore::Seq(before_seq), agent_session)
    }

    pub fn clear_stop_before(
        &self,
        session: &str,
        before: StopBefore,
        agent_session: Option<&str>,
    ) -> Result<bool, String> {
        let key = format!("{STOP_KEY}{session}");
        let db = self.lock();
        if let StopBefore::Failed(gen) = before {
            if agent_session.is_some() || self.failed_stops_lock().get(session) != Some(gen) {
                return Ok(false);
            }
            db.execute("DELETE FROM meta WHERE key = ?1", [key])
                .map_err(db_err)?;
            self.failed_stops_lock().clear_if(session, gen);
            return Ok(true);
        }
        let StopBefore::Seq(before_seq) = before else {
            return Ok(false);
        };
        if self.failed_stops_lock().get(session).is_some() {
            return Ok(false);
        }
        let changed = match (before_seq, agent_session) {
            (Some(seq), Some(agent)) => db.execute(
                "DELETE FROM meta
                 WHERE key = ?1
                   AND json_valid(value)
                   AND json_type(value) = 'object'
                   AND json_extract(value, '$.seq') = ?2
                   AND json_extract(value, '$.by.kind') = 'agent'
                   AND json_extract(value, '$.by.session') = ?3",
                params![key, seq as i64, agent],
            ),
            (Some(seq), None) => db.execute(
                "DELETE FROM meta
                 WHERE key = ?1
                   AND json_valid(value)
                   AND json_type(value) = 'object'
                   AND json_extract(value, '$.seq') = ?2",
                params![key, seq as i64],
            ),
            (None, Some(_)) => return Ok(false),
            (None, None) => db.execute(
                "DELETE FROM meta
                 WHERE key = ?1
                   AND (NOT json_valid(value)
                        OR json_type(value) != 'object'
                        OR json_extract(value, '$.seq') IS NULL)",
                [key],
            ),
        }
        .map_err(db_err)?;
        Ok(changed > 0)
    }

    pub fn undo_stop(
        &self,
        session: &str,
        own_seq: u64,
        previous: Option<&StopRecord>,
    ) -> Result<bool, String> {
        let key = format!("{STOP_KEY}{session}");
        let db = self.lock();
        let changed = match previous {
            Some(record) => {
                let encoded = serde_json::to_string(record).map_err(|e| e.to_string())?;
                db.execute(
                    "UPDATE meta SET value = ?2
                     WHERE key = ?1
                       AND json_valid(value)
                       AND json_type(value) = 'object'
                       AND json_extract(value, '$.seq') = ?3",
                    params![key, encoded, own_seq as i64],
                )
            }
            None => db.execute(
                "DELETE FROM meta
                 WHERE key = ?1
                   AND json_valid(value)
                   AND json_type(value) = 'object'
                   AND json_extract(value, '$.seq') = ?2",
                params![key, own_seq as i64],
            ),
        }
        .map_err(db_err)?;
        Ok(changed > 0)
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
            assert!(got.seq.is_some(), "{id}");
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
        assert_eq!(legacy.seq, None);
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
        }
    }

    #[test]
    fn clear_and_restop_in_the_same_millisecond_changes_seq_and_undo_checks_own_seq() {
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
        assert_ne!(first.seq, second.seq);
        assert!(!store
            .undo_stop("codex:1", first.seq.unwrap(), None)
            .unwrap());
        assert_eq!(store.stop_record("codex:1").unwrap(), Some(second.clone()));
        assert!(store
            .undo_stop("codex:1", second.seq.unwrap(), Some(&first))
            .unwrap());
        assert_eq!(store.stop_record("codex:1").unwrap(), Some(first.clone()));
        assert!(store
            .undo_stop("codex:1", first.seq.unwrap(), None)
            .unwrap());
        assert_eq!(store.stop_record("codex:1").unwrap(), None);
    }

    #[test]
    fn listed_user_stops_are_never_dropped_by_age_or_count() {
        let store = OutboxStore::in_memory_for_tests();
        let listed = || HashSet::from(["codex:keep".to_string()]);
        store
            .record_stop_keeping(
                "codex:keep",
                1_000,
                StopBy::User {
                    via: Some("app".into()),
                },
                listed,
            )
            .unwrap();
        let now = 2_000 + KEPT_MS;
        store
            .record_stop_keeping(
                "codex:old-unlisted",
                1_000,
                StopBy::User {
                    via: Some("app".into()),
                },
                listed,
            )
            .unwrap();
        for i in 0..(KEEP_STOPS + 25) {
            store
                .record_stop_keeping(
                    &format!("codex:agent-{i}"),
                    now + i as i64,
                    StopBy::Agent {
                        session: Some("p".into()),
                    },
                    listed,
                )
                .unwrap();
        }
        assert!(store.stop_record("codex:keep").unwrap().is_some());
        assert_eq!(store.stop_record("codex:old-unlisted").unwrap(), None);
        assert_eq!(store.stop_record("codex:agent-0").unwrap(), None);
    }

    #[test]
    fn clear_stop_if_matches_seq_and_blocks_agent_clearing_user_stop() {
        let store = OutboxStore::in_memory_for_tests();
        let user = store
            .record_stop(
                "codex:1",
                100,
                StopBy::User {
                    via: Some("app".into()),
                },
            )
            .unwrap();
        assert!(!store.clear_stop_if("codex:1", None, None).unwrap());
        assert!(!store
            .clear_stop_if("codex:1", Some(user.seq), Some("parent"))
            .unwrap());
        assert!(store.stop_record("codex:1").unwrap().is_some());
        assert!(store
            .clear_stop_if("codex:1", Some(user.seq), None)
            .unwrap());
        assert_eq!(store.stop_record("codex:1").unwrap(), None);
        let parent = store
            .record_stop(
                "codex:2",
                200,
                StopBy::Agent {
                    session: Some("parent".into()),
                },
            )
            .unwrap();
        let newer_user = store
            .record_stop(
                "codex:2",
                300,
                StopBy::User {
                    via: Some("app".into()),
                },
            )
            .unwrap();
        assert!(!store
            .clear_stop_if("codex:2", Some(parent.seq), None)
            .unwrap());
        assert_eq!(
            store.stop_record("codex:2").unwrap(),
            Some(newer_user.clone())
        );
        assert!(store
            .clear_stop_if("codex:2", Some(newer_user.seq), None)
            .unwrap());
        assert_eq!(store.stop_record("codex:2").unwrap(), None);
        let own = store
            .record_stop(
                "codex:3",
                400,
                StopBy::Agent {
                    session: Some("parent".into()),
                },
            )
            .unwrap();
        assert!(!store
            .clear_stop_if("codex:3", Some(own.seq), Some("other"))
            .unwrap());
        assert!(store
            .clear_stop_if("codex:3", Some(own.seq), Some("parent"))
            .unwrap());
        assert_eq!(store.stop_record("codex:3").unwrap(), None);
        store.note_failed_stop("codex:fail");
        assert!(store.stop_record("codex:fail").is_err());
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

    #[test]
    fn clear_stop_only_deletes_session_stop_key_and_keeps_outbox_stopped() {
        let store = OutboxStore::in_memory_for_tests();
        store.note_stop("job-1", 5_000).unwrap();
        store
            .record_stop("job-1", 5_000, StopBy::User { via: None })
            .unwrap();
        store.clear_stop("job-1").unwrap();
        assert_eq!(store.stop_noted("job-1").unwrap(), Some(5_000));
        let db = store.lock();
        let raw: Option<String> = db
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                ["session.stop:job-1"],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        assert_eq!(raw, None);
    }

    #[test]
    fn failed_stop_clears_after_good_write_or_clear_and_stays_bounded() {
        let store = OutboxStore::in_memory_for_tests();
        store.note_failed_stop("s1");
        assert!(store.stop_record("s1").is_err());
        let saved = store
            .record_stop(
                "s1",
                100,
                StopBy::User {
                    via: Some("app".into()),
                },
            )
            .unwrap();
        assert_eq!(store.stop_record("s1").unwrap(), Some(saved));

        store.note_failed_stop("s2");
        assert!(store.stop_record("s2").is_err());
        store.clear_stop("s2").unwrap();
        assert_eq!(store.stop_record("s2").unwrap(), None);

        for i in 0..(KEEP_STOPS + 100) {
            store.note_failed_stop(&format!("f-{i}"));
        }
        assert_eq!(store.stop_record("f-0").unwrap(), None);
        assert!(store
            .stop_record(&format!("f-{}", KEEP_STOPS + 99))
            .is_err());

        store.note_failed_stop("s3");
        let first_fail = store.stop_before("s3").unwrap();
        assert!(!store
            .clear_stop_before("s3", first_fail, Some("parent"))
            .unwrap());
        assert!(store.stop_record("s3").is_err());
        store.note_failed_stop("s3");
        assert!(!store.clear_stop_before("s3", first_fail, None).unwrap());
        assert!(store.stop_record("s3").is_err());
        let latest_fail = store.stop_before("s3").unwrap();
        assert!(store.clear_stop_before("s3", latest_fail, None).unwrap());
        assert_eq!(store.stop_record("s3").unwrap(), None);
    }

    #[test]
    fn record_stop_keeping_does_not_hold_db_lock_while_listing() {
        use std::sync::{mpsc, Arc};
        use std::time::Duration;
        let store = Arc::new(OutboxStore::in_memory_for_tests());
        store
            .record_stop(
                "old-user",
                1_000,
                StopBy::User {
                    via: Some("app".into()),
                },
            )
            .unwrap();
        let (tx, rx) = mpsc::channel();
        let reader = Arc::clone(&store);
        let handle_slot = Arc::new(std::sync::Mutex::new(None));
        let slot_copy = Arc::clone(&handle_slot);
        let now = 2_000 + KEPT_MS;
        store
            .record_stop_keeping("fresh", now, StopBy::User { via: None }, || {
                let handle = std::thread::spawn(move || {
                    let _ = reader.stop_record("old-user");
                    let _ = tx.send(());
                });
                *slot_copy.lock().unwrap() = Some(handle);
                assert!(
                    rx.recv_timeout(Duration::from_millis(500)).is_ok(),
                    "outbox db lock was held while listing sessions"
                );
                HashSet::from(["old-user".to_string()])
            })
            .unwrap();
        if let Some(handle) = handle_slot.lock().unwrap().take() {
            handle.join().unwrap();
        }
        assert!(store.stop_record("old-user").unwrap().is_some());
    }
}
