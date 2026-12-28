use crate::store;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

pub const DOC: &str = "removedSessions";

pub const KEPT: usize = 4_096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
    pub store: &'static str,
    pub steps: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Gone {
    at: i64,
    #[serde(default)]
    counts: BTreeMap<String, u64>,
}

type Kept = HashMap<String, Gone>;

enum Verdict {
    Stays,
    Takes(Count),
    Ends,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removed(Kept);

fn parsed(text: Option<&str>) -> Kept {
    text.and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default()
}

fn verdict(was: &Gone, count: Option<Count>, read_ms: i64) -> Verdict {
    let Some(count) = count.filter(|count| count.steps > 0 && read_ms > was.at) else {
        return Verdict::Stays;
    };
    match was.counts.get(count.store) {
        None => Verdict::Takes(count),
        Some(kept) if *kept == count.steps => Verdict::Stays,
        Some(_) => Verdict::Ends,
    }
}

fn judge(kept: &mut Kept, rows: &[(String, Option<Count>)], read_ms: i64) {
    for (row, count) in rows {
        let Some(was) = kept.get_mut(row) else {
            continue;
        };
        match verdict(was, *count, read_ms) {
            Verdict::Stays => {}
            Verdict::Takes(count) => {
                was.counts.insert(count.store.to_owned(), count.steps);
            }
            Verdict::Ends => {
                kept.remove(row);
            }
        }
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

    fn moves(&self, rows: &[(String, Option<Count>)], read_ms: i64) -> bool {
        rows.iter().any(|(row, count)| {
            self.0
                .get(row)
                .is_some_and(|was| !matches!(verdict(was, *count, read_ms), Verdict::Stays))
        })
    }

    pub fn after(
        &self,
        rows: impl IntoIterator<Item = (String, Option<Count>)>,
        read_ms: i64,
    ) -> Removed {
        let mut after = self.clone();
        if !after.0.is_empty() {
            let rows: Vec<_> = rows.into_iter().collect();
            judge(&mut after.0, &rows, read_ms);
        }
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
        counts: impl IntoIterator<Item = Count>,
    ) -> Result<(), String> {
        let counts: BTreeMap<String, u64> = counts
            .into_iter()
            .filter(|count| count.steps > 0)
            .map(|count| (count.store.to_owned(), count.steps))
            .collect();
        self.write(|kept| {
            kept.insert(row.to_owned(), Gone { at: at_ms, counts });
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
        rows: impl IntoIterator<Item = (String, Option<Count>)>,
        read_ms: i64,
    ) -> Arc<Removed> {
        let current = self.current();
        if current.0.is_empty() {
            return current;
        }
        let rows: Vec<_> = rows.into_iter().collect();
        if !current.moves(&rows, read_ms) {
            return current;
        }
        self.write(|kept| judge(kept, &rows, read_ms))
            .unwrap_or(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn cli(steps: u64) -> Option<Count> {
        let store = "cli";
        Some(Count { store, steps })
    }

    fn app(steps: u64) -> Option<Count> {
        let store = "app";
        Some(Count { store, steps })
    }

    fn read(count: Option<Count>) -> [(String, Option<Count>); 1] {
        [("agy:one".to_owned(), count)]
    }

    #[test]
    fn a_removed_session_stays_removed_until_a_read_shows_another_count() {
        let tmp = TempDir::new("removed-sessions");
        let data = tmp.path("data");
        assert_eq!(Removed::read(&data), Removed::default());
        let removals = Removals::new(data.clone());
        assert!(!removals.current().hides("agy:one"));
        let counts = [cli(40), app(38)].into_iter().flatten();
        removals.remember("agy:one", 1_000, counts).unwrap();
        for count in [cli(40), app(38), cli(0), None] {
            assert!(removals.seen(read(count), 9_000).hides("agy:one"));
        }
        assert!(removals.seen(read(cli(34)), 1_000).hides("agy:one"));
        assert!(!removals.seen(read(cli(34)), 9_000).hides("agy:one"));
        assert!(!removals.seen(read(cli(40)), 9_000).hides("agy:one"));
        assert!(!Removed::read(&data).hides("agy:one"));
    }

    #[test]
    fn each_store_is_compared_with_its_own_count_only() {
        let tmp = TempDir::new("removed-sessions-stores");
        let removals = Removals::new(tmp.path("data"));
        removals.remember("agy:one", 1_000, cli(40)).unwrap();
        for count in [app(38), app(38), cli(40)] {
            assert!(removals.seen(read(count), 9_000).hides("agy:one"));
        }
        assert!(!removals.seen(read(app(39)), 9_000).hides("agy:one"));
    }

    #[test]
    fn a_removal_without_a_count_takes_the_first_one_of_each_store() {
        let tmp = TempDir::new("removed-sessions-uncounted");
        let data = tmp.path("data");
        let removals = Removals::new(data.clone());
        removals.remember("agy:one", 1_000, []).unwrap();
        assert!(removals.seen(read(None), 9_000).hides("agy:one"));
        assert!(removals.seen(read(cli(4)), 9_000).hides("agy:one"));
        let kept = Removed::read(&data);
        assert!(kept.after(read(cli(4)), 9_000).hides("agy:one"));
        assert!(kept.after(read(app(9)), 9_000).hides("agy:one"));
        assert!(!kept.after(read(cli(6)), 9_000).hides("agy:one"));
        assert!(kept.hides("agy:one"), "looking changes nothing");
    }

    #[test]
    fn a_session_that_is_sent_to_is_no_longer_removed() {
        let tmp = TempDir::new("removed-sessions-sent");
        let data = tmp.path("data");
        let removals = Removals::new(data.clone());
        removals.remember("agy:one", 1_000, cli(4)).unwrap();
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
                let counts = BTreeMap::new();
                (format!("agy:{n}"), Gone { at, counts })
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
