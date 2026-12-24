use crate::providers_record::LastSwitched;
use notchling_engine::activity::{ActivityRow, DbQuery, EventsDb};
use notchling_engine::cost::account_log::{AccountSwitches, Entry};
use notchling_events::kinds::choices::Provider;
use std::sync::{Arc, Mutex, OnceLock};

const KIND: &str = "account.switched";
const MOST: usize = 10_000;

#[derive(Default)]
pub struct DbSwitches {
    db: OnceLock<Arc<Mutex<EventsDb>>>,
}

impl DbSwitches {
    pub fn new() -> Arc<DbSwitches> {
        Arc::new(DbSwitches::default())
    }

    pub fn set(&self, db: Arc<Mutex<EventsDb>>) {
        let _ = self.db.set(db);
    }
}

impl DbSwitches {
    fn rows(&self, provider: Provider) -> Vec<ActivityRow> {
        let Some(db) = self.db.get() else {
            return Vec::new();
        };
        let db = db.lock().unwrap_or_else(|e| e.into_inner());
        db.list(&DbQuery {
            kinds: vec![KIND.to_owned()],
            provider: Some(provider.name().to_owned()),
            limit: MOST,
            ..DbQuery::default()
        })
        .unwrap_or_default()
    }
}

fn went_to(row: &ActivityRow) -> Option<String> {
    row.fields()
        .get("to")
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

impl LastSwitched for DbSwitches {
    fn last(&self, provider: Provider) -> Option<String> {
        self.rows(provider)
            .iter()
            .filter(|row| row.outcome == "ok")
            .filter(|row| {
                row.fields()
                    .get("provider")
                    .and_then(serde_json::Value::as_str)
                    == Some(provider.name())
            })
            .find_map(went_to)
    }
}

impl AccountSwitches for DbSwitches {
    fn switches(&self) -> Vec<Entry> {
        let mut entries: Vec<Entry> = self
            .rows(Provider::Claude)
            .into_iter()
            .filter(|row| row.outcome == "ok")
            .filter_map(|row| {
                Some(Entry {
                    at: row.ts as f64 / 1000.0,
                    id: went_to(&row)?,
                })
            })
            .collect();
        entries.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
        entries
    }
}

#[cfg(test)]
#[path = "history_roads_tests.rs"]
mod road_tests;
#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
