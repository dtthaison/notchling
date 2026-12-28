use crate::store;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

pub const DOC: &str = "removedSessions";

pub const KEPT: usize = 4_096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Gone {
    at: i64,
    #[serde(default)]
    lengths: Vec<u64>,
}

type Kept = HashMap<String, Gone>;

struct Change {
    row: String,
    was: Gone,
    now: Option<Gone>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removed(Kept);

fn parsed(text: Option<&str>) -> Kept {
    text.and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default()
}

fn judged(row: String, was: Gone, length: Option<u64>, read_ms: i64) -> Option<Change> {
    let length = length.filter(|length| *length > 0 && read_ms > was.at)?;
    if was.lengths.contains(&length) {
        return None;
    }
    let now = was.lengths.is_empty().then(|| Gone {
        lengths: vec![length],
        ..was.clone()
    });
    Some(Change { row, was, now })
}

fn apply(kept: &mut Kept, changes: Vec<Change>) {
    for change in changes {
        if kept.get(&change.row) != Some(&change.was) {
            continue;
        }
        match change.now {
            Some(now) => kept.insert(change.row, now),
            None => kept.remove(&change.row),
        };
    }
}

impl Removed {
    pub fn read(data_dir: &Path) -> Removed {
        Removed::read_checked(data_dir).unwrap_or_default()
    }

    fn read_checked(data_dir: &Path) -> Result<Removed, String> {
        let text = store::doc(data_dir, DOC)?;
        Ok(Removed(parsed(text.as_deref())))
    }

    pub fn hides(&self, row: &str) -> bool {
        self.0.contains_key(row)
    }

    fn changes(
        &self,
        rows: impl IntoIterator<Item = (String, Option<u64>)>,
        read_ms: i64,
    ) -> Vec<Change> {
        if self.0.is_empty() {
            return Vec::new();
        }
        rows.into_iter()
            .filter_map(|(row, length)| {
                let was = self.0.get(&row)?.clone();
                judged(row, was, length, read_ms)
            })
            .collect()
    }

    pub fn after(
        &self,
        rows: impl IntoIterator<Item = (String, Option<u64>)>,
        read_ms: i64,
    ) -> Removed {
        let mut after = self.clone();
        apply(&mut after.0, self.changes(rows, read_ms));
        after
    }
}

#[derive(Debug)]
pub struct Removals {
    data_dir: PathBuf,
    current: Mutex<Option<Arc<Removed>>>,
}

impl Removals {
    pub fn new(data_dir: PathBuf) -> Removals {
        Removals {
            data_dir,
            current: Mutex::new(None),
        }
    }

    pub fn current(&self) -> Arc<Removed> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(removed) = current.as_ref() {
            return removed.clone();
        }
        match Removed::read_checked(&self.data_dir) {
            Ok(removed) => current.insert(Arc::new(removed)).clone(),
            Err(_) => Arc::default(),
        }
    }

    fn write(&self, change: impl FnOnce(&mut Kept)) -> Result<Arc<Removed>, String> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let mut kept = Kept::new();
        store::update_doc(&self.data_dir, DOC, |old| {
            kept = parsed(old.as_deref());
            change(&mut kept);
            serde_json::to_string(&kept)
                .map(Some)
                .map_err(|e| e.to_string())
        })?;
        Ok(current.insert(Arc::new(Removed(kept))).clone())
    }

    pub fn remember(
        &self,
        row: &str,
        at_ms: i64,
        lengths: impl IntoIterator<Item = u64>,
    ) -> Result<(), String> {
        let lengths = lengths.into_iter().collect();
        self.write(|kept| {
            kept.insert(row.to_owned(), Gone { at: at_ms, lengths });
            while kept.len() > KEPT {
                let oldest = kept
                    .iter()
                    .min_by_key(|(_, gone)| gone.at)
                    .map(|(row, _)| row.clone());
                let Some(oldest) = oldest else { break };
                kept.remove(&oldest);
            }
        })?;
        Ok(())
    }

    pub fn forget(&self, row: &str) -> Result<(), String> {
        if self.current().hides(row) {
            self.write(|kept| {
                kept.remove(row);
            })?;
        }
        Ok(())
    }

    pub fn seen(
        &self,
        rows: impl IntoIterator<Item = (String, Option<u64>)>,
        read_ms: i64,
    ) -> Arc<Removed> {
        let current = self.current();
        let changes = current.changes(rows, read_ms);
        if changes.is_empty() {
            return current;
        }
        self.write(|kept| apply(kept, changes)).unwrap_or(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn read(length: Option<u64>) -> [(String, Option<u64>); 1] {
        [("agy:one".to_owned(), length)]
    }

    #[test]
    fn a_removed_session_stays_removed_until_a_read_shows_another_count() {
        let tmp = TempDir::new("removed-sessions");
        let data = tmp.path("data");
        assert_eq!(Removed::read(&data), Removed::default());
        let removals = Removals::new(data.clone());
        assert!(!removals.current().hides("agy:one"));
        removals.remember("agy:one", 1_000, [40, 38]).unwrap();
        for length in [Some(40), Some(38), Some(0), None] {
            assert!(removals.seen(read(length), 9_000).hides("agy:one"));
        }
        assert!(removals.seen(read(Some(34)), 1_000).hides("agy:one"));
        assert!(!removals.seen(read(Some(34)), 9_000).hides("agy:one"));
        assert!(!removals.seen(read(Some(40)), 9_000).hides("agy:one"));
        assert!(!Removed::read(&data).hides("agy:one"));
    }

    #[test]
    fn a_removal_without_a_count_takes_the_first_one_read() {
        let tmp = TempDir::new("removed-sessions-uncounted");
        let data = tmp.path("data");
        let removals = Removals::new(data.clone());
        removals.remember("agy:one", 1_000, []).unwrap();
        assert!(removals.seen(read(None), 9_000).hides("agy:one"));
        assert!(removals.seen(read(Some(4)), 9_000).hides("agy:one"));
        let kept = Removed::read(&data);
        assert!(kept.after(read(Some(4)), 9_000).hides("agy:one"));
        assert!(!kept.after(read(Some(6)), 9_000).hides("agy:one"));
        assert!(kept.hides("agy:one"), "looking changes nothing");
    }

    #[test]
    fn a_session_that_is_sent_to_is_no_longer_removed() {
        let tmp = TempDir::new("removed-sessions-sent");
        let data = tmp.path("data");
        let removals = Removals::new(data.clone());
        removals.remember("agy:one", 1_000, [4]).unwrap();
        removals.forget("agy:one").unwrap();
        assert!(!removals.current().hides("agy:one"));
        assert!(!Removed::read(&data).hides("agy:one"));
    }

    #[test]
    fn only_the_newest_removals_are_kept_however_old() {
        let tmp = TempDir::new("removed-sessions-old");
        let data = tmp.path("data");
        let full: Kept = (0..KEPT)
            .map(|n| {
                let at = n as i64;
                let lengths = Vec::new();
                (format!("agy:{n}"), Gone { at, lengths })
            })
            .collect();
        let text = serde_json::to_string(&full).unwrap();
        store::update_doc(&data, DOC, |_| Ok(Some(text.clone()))).unwrap();
        let removals = Removals::new(data.clone());
        removals.remember("agy:new", i64::MAX, []).unwrap();
        let removed = removals.current();
        assert!(!removed.hides("agy:0"));
        assert!(removed.hides("agy:1"));
        assert!(removed.hides("agy:new"));
        assert_eq!(removed.0.len(), KEPT);
        assert_eq!(Removed::read(&data), *removed);
    }
}
