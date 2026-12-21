use super::run_sessions::RunSession;
use super::store::{BotStore, StoreError};
use notchling_engine::cost::ledger::Call;
use notchling_engine::cost::CostService;
use rusqlite::params;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

pub const LEDGER_WAIT: Duration = Duration::from_secs(2);
pub const SOURCE_LEDGER: &str = "ledger";
pub const SOURCE_RECORDED: &str = "recorded";
pub const SOURCE_NONE: &str = "none";

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub calls: Vec<Call>,
    pub complete: bool,
}

pub trait CallSource: Send + Sync {
    fn calls_of(&self, sessions: &[String]) -> Option<Found>;
}

pub struct LedgerSource {
    service: Arc<CostService>,
    now: Arc<dyn Fn() -> f64 + Send + Sync>,
}

impl LedgerSource {
    pub fn new(service: Arc<CostService>, now: Arc<dyn Fn() -> f64 + Send + Sync>) -> Self {
        Self { service, now }
    }
}

impl CallSource for LedgerSource {
    fn calls_of(&self, sessions: &[String]) -> Option<Found> {
        let (calls, complete) =
            self.service
                .calls_of_sessions((self.now)(), LEDGER_WAIT, sessions)?;
        Some(Found { calls, complete })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunRow {
    pub run: String,
    pub item: Option<String>,
    pub step: Option<String>,
    pub tool: String,
    pub model: String,
    pub delegate: Option<String>,
    pub started: i64,
    pub ended: Option<i64>,
    pub units: Option<f64>,
    pub sessions: Vec<RunSession>,
}

impl RunRow {
    fn session_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.sessions.iter().map(|s| s.session.clone()).collect();
        if let Some(delegate) = self.delegate.as_deref().filter(|d| !d.is_empty()) {
            ids.push(delegate.to_string());
        }
        ids
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunCost {
    pub run: String,
    pub step: Option<String>,
    pub tool: String,
    pub model: String,
    pub started: i64,
    pub ended: Option<i64>,
    pub calls: u64,
    pub tokens: u64,
    pub units: f64,
    pub unpriced: u64,
    pub used: Vec<String>,
    pub source: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CostItem {
    pub id: String,
    pub project: String,
    pub organization: String,
    pub state: String,
    pub merged: bool,
    pub stamp: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemCost {
    pub item: String,
    pub project: String,
    pub state: String,
    pub merged: bool,
    pub runs: Vec<RunCost>,
    pub tokens: u64,
    pub units: f64,
    pub unpriced: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MergedMean {
    pub merged: u32,
    pub units: f64,
    pub tokens: u64,
    pub total_units: f64,
    pub total_tokens: u64,
}

pub fn mean_per_merged(items: &[ItemCost]) -> MergedMean {
    let merged: Vec<&ItemCost> = items.iter().filter(|i| i.merged).collect();
    let count = merged.len() as u32;
    let total_units = merged.iter().fold(0.0, |a, i| a + i.units);
    let total_tokens: u64 = merged.iter().map(|i| i.tokens).sum();
    if count == 0 {
        return MergedMean::default();
    }
    MergedMean {
        merged: count,
        units: total_units / f64::from(count),
        tokens: total_tokens / u64::from(count),
        total_units,
        total_tokens,
    }
}

const MERGED: &str = "state = 'done' AND EXISTS (
    SELECT 1 FROM work_events e
    WHERE e.item = work_items.id AND e.kind = 'transitioned' AND e.to_state = 'done'
      AND e.from_state IN ('review', 'waiting_for_you:merge'))";

impl BotStore {
    pub fn run_rows_of_items(&self, items: &[String]) -> Result<Vec<RunRow>, StoreError> {
        let mut rows = Vec::new();
        {
            let db = self.lock();
            let mut query = db.prepare(
                "SELECT id, item, step, tool, model, delegate, started_ms, ended_ms, units
                 FROM bot_runs WHERE item = ?1 ORDER BY started_ms, rowid",
            )?;
            for item in items {
                let found = query.query_map(params![item], |r| {
                    Ok(RunRow {
                        run: r.get(0)?,
                        item: r.get(1)?,
                        step: r.get(2)?,
                        tool: r.get(3)?,
                        model: r.get(4)?,
                        delegate: r.get(5)?,
                        started: r.get(6)?,
                        ended: r.get(7)?,
                        units: r.get(8)?,
                        sessions: Vec::new(),
                    })
                })?;
                for row in found {
                    rows.push(row?);
                }
            }
        }
        for row in &mut rows {
            row.sessions = self.run_sessions(&row.run)?;
        }
        Ok(rows)
    }

    pub fn run_rows_since(&self, since_ms: i64) -> Result<Vec<RunRow>, StoreError> {
        let mut rows = Vec::new();
        {
            let db = self.lock();
            let mut query = db.prepare(
                "SELECT id, item, step, tool, model, delegate, started_ms, ended_ms, units
                 FROM bot_runs WHERE started_ms >= ?1 ORDER BY started_ms, rowid",
            )?;
            let found = query.query_map(params![since_ms], |r| {
                Ok(RunRow {
                    run: r.get(0)?,
                    item: r.get(1)?,
                    step: r.get(2)?,
                    tool: r.get(3)?,
                    model: r.get(4)?,
                    delegate: r.get(5)?,
                    started: r.get(6)?,
                    ended: r.get(7)?,
                    units: r.get(8)?,
                    sessions: Vec::new(),
                })
            })?;
            for row in found {
                rows.push(row?);
            }
        }
        for row in &mut rows {
            row.sessions = self.run_sessions(&row.run)?;
        }
        Ok(rows)
    }

    pub fn cost_items(
        &self,
        project: Option<&str>,
        since: Option<i64>,
    ) -> Result<Vec<CostItem>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(&format!(
            "SELECT id, project, organization, state, {MERGED}, COALESCE(closed_ms, updated_ms)
             FROM work_items
             WHERE (?1 IS NULL OR project = ?1)
               AND (?2 IS NULL OR COALESCE(closed_ms, updated_ms) >= ?2)
             ORDER BY COALESCE(closed_ms, updated_ms) DESC, id"
        ))?;
        let rows = query.query_map(params![project, since], |r| {
            Ok(CostItem {
                id: r.get(0)?,
                project: r.get(1)?,
                organization: r.get(2)?,
                state: r.get(3)?,
                merged: r.get(4)?,
                stamp: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn cost_item(&self, id: &str) -> Result<Option<CostItem>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(&format!(
            "SELECT id, project, organization, state, {MERGED}, COALESCE(closed_ms, updated_ms)
             FROM work_items WHERE id = ?1"
        ))?;
        let mut rows = query.query_map(params![id], |r| {
            Ok(CostItem {
                id: r.get(0)?,
                project: r.get(1)?,
                organization: r.get(2)?,
                state: r.get(3)?,
                merged: r.get(4)?,
                stamp: r.get(5)?,
            })
        })?;
        Ok(rows.next().transpose()?)
    }

    pub fn set_run_units(&self, run: &str, units: f64) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE bot_runs SET units = ?2 WHERE id = ?1",
            params![run, units],
        )?;
        Ok(())
    }

    pub fn set_run_note(&self, run: &str, note: &str) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE bot_runs SET note = ?2 WHERE id = ?1",
            params![run, note],
        )?;
        Ok(())
    }

    pub fn run_note(&self, run: &str) -> Result<Option<String>, StoreError> {
        let db = self.lock();
        let mut statement = db.prepare("SELECT note FROM bot_runs WHERE id = ?1")?;
        let mut rows = statement.query_map(params![run], |r| r.get::<_, Option<String>>(0))?;
        Ok(rows.next().transpose()?.flatten())
    }

    pub fn set_item_units(&self, item: &str, units: f64) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE work_items SET units = ?2 WHERE id = ?1",
            params![item, units],
        )?;
        Ok(())
    }
}

fn owner_of<'a>(
    rows: &'a [RunRow],
    call: &Call,
    owners: &BTreeMap<&str, Vec<usize>>,
) -> Option<&'a RunRow> {
    let bound = owners.get(call.session.as_str())?;
    let at = (call.ts * 1000.0) as i64;
    let started = bound
        .iter()
        .map(|i| &rows[*i])
        .filter(|r| r.started <= at)
        .max_by_key(|r| r.started);
    started.or_else(|| bound.iter().map(|i| &rows[*i]).min_by_key(|r| r.started))
}

pub fn run_costs(
    store: &BotStore,
    source: &dyn CallSource,
    rows: &[RunRow],
) -> Result<(Vec<RunCost>, bool), StoreError> {
    let wanted: BTreeSet<String> = rows.iter().flat_map(RunRow::session_ids).collect();
    let found = if wanted.is_empty() {
        None
    } else {
        source.calls_of(&wanted.into_iter().collect::<Vec<_>>())
    };
    let complete = found.as_ref().is_none_or(|f| f.complete);
    let mut owners: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let ids: Vec<Vec<String>> = rows.iter().map(RunRow::session_ids).collect();
    for (i, list) in ids.iter().enumerate() {
        for id in list {
            let slot = owners.entry(id.as_str()).or_default();
            if !slot.contains(&i) {
                slot.push(i);
            }
        }
    }
    let mut by_run: BTreeMap<&str, Vec<&Call>> = BTreeMap::new();
    if let Some(found) = &found {
        for call in &found.calls {
            if let Some(row) = owner_of(rows, call, &owners) {
                by_run.entry(row.run.as_str()).or_default().push(call);
            }
        }
    }
    let mut out = Vec::new();
    for row in rows {
        let calls = by_run.get(row.run.as_str()).cloned().unwrap_or_default();
        let mut cost = RunCost {
            run: row.run.clone(),
            step: row.step.clone(),
            tool: row.tool.clone(),
            model: row.model.clone(),
            started: row.started,
            ended: row.ended,
            calls: calls.len() as u64,
            tokens: calls.iter().map(|c| c.tokens()).sum(),
            units: calls.iter().filter_map(|c| c.cost).fold(0.0, |a, c| a + c),
            unpriced: calls.iter().filter(|c| c.cost.is_none()).count() as u64,
            used: calls
                .iter()
                .map(|c| c.model.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            source: SOURCE_LEDGER,
        };
        if calls.is_empty() {
            match row.units {
                Some(units) => {
                    cost.units = units;
                    cost.source = SOURCE_RECORDED;
                }
                None => cost.source = SOURCE_NONE,
            }
        } else if row.units != Some(cost.units) {
            store.set_run_units(&row.run, cost.units)?;
        }
        out.push(cost);
    }
    Ok((out, complete))
}

pub fn units_since(
    store: &BotStore,
    source: &dyn CallSource,
    since_ms: i64,
) -> Result<f64, StoreError> {
    let rows = store.run_rows_since(since_ms)?;
    let (costs, _) = run_costs(store, source, &rows)?;
    Ok(costs.iter().fold(0.0, |a, c| a + c.units))
}

pub fn item_costs(
    store: &BotStore,
    source: &dyn CallSource,
    items: &[CostItem],
) -> Result<(Vec<ItemCost>, bool), StoreError> {
    let ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
    let rows = store.run_rows_of_items(&ids)?;
    let (costs, complete) = run_costs(store, source, &rows)?;
    let mut grouped: BTreeMap<&str, Vec<RunCost>> = BTreeMap::new();
    for (row, cost) in rows.iter().zip(costs) {
        if let Some(item) = row.item.as_deref() {
            grouped.entry(item).or_default().push(cost);
        }
    }
    let mut out = Vec::new();
    for item in items {
        let runs = grouped.remove(item.id.as_str()).unwrap_or_default();
        let units = runs.iter().fold(0.0, |a, r| a + r.units);
        if runs.iter().any(|r| r.source == SOURCE_LEDGER) {
            store.set_item_units(&item.id, units)?;
        }
        out.push(ItemCost {
            item: item.id.clone(),
            project: item.project.clone(),
            state: item.state.clone(),
            merged: item.merged,
            tokens: runs.iter().map(|r| r.tokens).sum(),
            unpriced: runs.iter().map(|r| r.unpriced).sum(),
            units,
            runs,
        });
    }
    Ok((out, complete))
}

#[cfg(test)]
#[path = "cost_tests.rs"]
mod tests;
