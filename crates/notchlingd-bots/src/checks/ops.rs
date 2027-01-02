use crate::checks_projects::{group_cards, project_label, project_root};
use crate::op_group::OpGroup;
use notchling_engine::bridge::net::files::iso8601;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use notchling_work::checks::files::DiskFiles;
use notchling_work::checks::model::{Scorecard, DETECTOR_VERSION};
use notchling_work::checks::{scan, NoSpawn};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const MAX_KEPT: usize = 64;
pub const SCORECARDS_FILE: &str = "checks/scorecards.json";

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

fn load_cards(path: Option<&Path>) -> BTreeMap<String, Scorecard> {
    let saved = path
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<BTreeMap<String, Scorecard>>(&b).ok())
        .unwrap_or_default();
    group_cards(saved.into_iter().collect(), &project_label)
}

fn save_cards(path: &Path, cards: &BTreeMap<String, Scorecard>) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let bytes = serde_json::to_vec(cards).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn next_older<'a>(older: &'a [PathBuf], last: Option<&PathBuf>) -> Option<&'a PathBuf> {
    let after = |root: &&PathBuf| last.is_some_and(|last| *root > last);
    older.iter().find(after).or(older.first())
}

pub struct ChecksOps {
    kept: Mutex<BTreeMap<String, Scorecard>>,
    last_older: Mutex<Option<PathBuf>>,
    cards_file: Option<PathBuf>,
    pub(crate) clock: Clock,
    pub(crate) nightly: crate::checks_nightly::Nightly,
    pub(crate) sets: crate::checks_sets::Sets,
    pub(crate) gate: crate::checks_gate::Gate,
    pub(crate) mistakes: crate::checks_mistakes::Mistakes,
    pub(crate) evals: crate::checks_evals::Evals,
    pub(crate) upgrades: crate::checks_upgrades::Upgrades,
    pub(crate) offers: crate::checks_asks::offers::Offers,
    pub(crate) rules_bots: std::sync::OnceLock<Arc<dyn crate::checks_asks::rules::RulesBots>>,
    pub(crate) reviewer: std::sync::OnceLock<crate::checks_reviewer::ReviewerLookup>,
    pub(crate) me: std::sync::Weak<ChecksOps>,
}

impl ChecksOps {
    pub fn new(clock: Clock) -> Arc<ChecksOps> {
        ChecksOps::with_data(clock, None, None)
    }

    pub fn with_data(
        clock: Clock,
        data_dir: Option<&Path>,
        socket: Option<&Path>,
    ) -> Arc<ChecksOps> {
        ChecksOps::build(clock, data_dir, socket, None)
    }

    pub fn build(
        clock: Clock,
        data_dir: Option<&Path>,
        socket: Option<&Path>,
        home: Option<&Path>,
    ) -> Arc<ChecksOps> {
        let cards_file = data_dir.map(|d| d.join(SCORECARDS_FILE));
        Arc::new_cyclic(|me| ChecksOps {
            kept: Mutex::new(load_cards(cards_file.as_deref())),
            last_older: Mutex::new(None),
            cards_file,
            clock,
            nightly: crate::checks_nightly::Nightly::new(data_dir, home),
            sets: crate::checks_sets::Sets::new(data_dir, socket, home),
            gate: crate::checks_gate::Gate::new(data_dir),
            mistakes: crate::checks_mistakes::Mistakes::new(data_dir),
            evals: crate::checks_evals::Evals::new(data_dir),
            upgrades: crate::checks_upgrades::Upgrades::new(data_dir),
            offers: crate::checks_asks::offers::Offers::new(data_dir),
            rules_bots: std::sync::OnceLock::new(),
            reviewer: std::sync::OnceLock::new(),
            me: me.clone(),
        })
    }

    pub(crate) fn kept_projects(&self) -> Vec<String> {
        self.kept
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    pub fn now_iso(&self) -> String {
        iso8601((self.clock)())
    }

    pub fn for_layout(layout: &crate::layout::Layout) -> Arc<ChecksOps> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        ChecksOps::build(
            Arc::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0)
            }),
            Some(&layout.data_dir),
            Some(&layout.socket),
            home.as_deref(),
        )
    }

    fn prune_gone(&self) {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let before = kept.len();
        let current = std::mem::take(&mut *kept);
        *kept = group_cards(current.into_iter().collect(), &project_label);
        if kept.len() != before {
            if let Some(path) = &self.cards_file {
                let _ = save_cards(path, &kept);
            }
        }
    }

    fn scan_path(&self, root: &Path) -> Scorecard {
        let root = project_root(root);
        let label = root.display().to_string();
        let mut card = scan(&label, &DiskFiles::new(&root), &NoSpawn);
        card.scanned_at = Some(iso8601((self.clock)()));
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if !kept.contains_key(&label) && kept.len() >= MAX_KEPT {
            if let Some(oldest) = kept
                .iter()
                .min_by(|a, b| a.1.scanned_at.cmp(&b.1.scanned_at))
                .map(|(k, _)| k.clone())
            {
                kept.remove(&oldest);
            }
        }
        kept.insert(label, card.clone());
        if let Some(path) = &self.cards_file {
            let _ = save_cards(path, &kept);
        }
        drop(kept);
        self.shown(&card)
    }

    fn known_projects(&self) -> Vec<PathBuf> {
        let mut known: std::collections::BTreeSet<String> = self
            .sets
            .approvals_ref()
            .map(|a| a.all().into_iter().map(|a| a.project).collect())
            .unwrap_or_default();
        if let Some(settings) = &self.gate.settings {
            known.extend(settings.all().into_keys());
        }
        let roots: std::collections::BTreeSet<PathBuf> = known
            .into_iter()
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_dir())
            .map(|p| project_root(&p))
            .collect();
        roots.into_iter().collect()
    }

    pub(crate) fn kept_card(&self, label: &str) -> Option<Scorecard> {
        let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        kept.get(label).cloned()
    }

    fn usable(&self, label: &str) -> Option<Scorecard> {
        self.kept_card(label)
            .filter(|card| card.detector_version >= DETECTOR_VERSION)
    }

    fn scan_unseen(&self) {
        let mut roots = self.known_projects();
        roots.extend(self.kept_projects().into_iter().map(PathBuf::from));
        roots.sort();
        roots.dedup();
        let label = |root: &PathBuf| root.display().to_string();
        let (older, unseen): (Vec<PathBuf>, Vec<PathBuf>) = roots
            .into_iter()
            .filter(|root| root.is_dir() && self.usable(&label(root)).is_none())
            .partition(|root| self.kept_card(&label(root)).is_some());
        let mut last = self.last_older.lock().unwrap_or_else(|e| e.into_inner());
        *last = next_older(&older, last.as_ref()).cloned();
        let again = last.clone();
        drop(last);
        for root in unseen.iter().chain(&again) {
            self.scan_path(root);
        }
    }

    fn scan_op(&self, args: &Value) -> Result<Value, ApiError> {
        let root = project_path(args)?.ok_or_else(|| {
            ApiError::bad_request("checks.scan takes {\"path\": an absolute project folder}")
        })?;
        Ok(json!({"scorecard": self.scan_path(&root)}))
    }

    fn scorecard_op(&self, args: &Value) -> Result<Value, ApiError> {
        let Some(root) = project_path(args)? else {
            self.prune_gone();
            self.scan_unseen();
            let plain: Vec<Scorecard> = self
                .kept
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .cloned()
                .collect();
            let cards: Vec<Scorecard> = plain.iter().map(|card| self.shown(card)).collect();
            return Ok(json!({"scorecards": cards}));
        };
        let label = project_root(&root).display().to_string();
        let card = match self.usable(&label) {
            Some(card) => self.shown(&card),
            None => self.scan_path(&root),
        };
        Ok(json!({"scorecards": [card]}))
    }
}

pub fn project_path(args: &Value) -> Result<Option<PathBuf>, ApiError> {
    Ok(folder_path(args)?.map(|folder| project_root(&folder)))
}

pub fn folder_path(args: &Value) -> Result<Option<PathBuf>, ApiError> {
    let Some(raw) = args.get("path") else {
        return Ok(None);
    };
    let Some(text) = raw.as_str().filter(|t| !t.is_empty()) else {
        return Err(ApiError::bad_request("path must be a folder path"));
    };
    let path = Path::new(text);
    if !path.is_absolute() {
        return Err(ApiError::bad_request("path must be absolute"));
    }
    let real = std::fs::canonicalize(path)
        .map_err(|_| ApiError::bad_request(format!("no folder at {text}")))?;
    if !real.is_dir() {
        return Err(ApiError::bad_request(format!("{text} is not a folder")));
    }
    Ok(Some(real))
}

impl OpGroup for ChecksOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::CHECKS_SCAN | ops::CHECKS_SCORECARD | ops::CHECKS_CONFIG_GET => {
                Some(OpSpec::AGENT_READ)
            }
            ops::CHECKS_CI => Some(OpSpec::AGENT_READ),
            ops::CHECKS_NIGHTLY_STATUS => Some(OpSpec::AGENT_READ),
            ops::CHECKS_NIGHTLY_RUN_NOW | ops::CHECKS_NIGHTLY_WINDOW => Some(OpSpec::AGENT_ACTS),
            ops::CHECKS_RUN => Some(OpSpec::AGENT_ACTS),
            ops::CHECKS_GATE_STATUS => Some(OpSpec::AGENT_READ),
            ops::CHECKS_QUEUE => Some(OpSpec::AGENT_READ),
            ops::CHECKS_MISTAKES_LIST => Some(OpSpec::AGENT_READ),
            ops::CHECKS_MISTAKES_PROPOSE | ops::CHECKS_MISTAKES_RECORD => Some(OpSpec::AGENT_ACTS),
            ops::CHECKS_MISTAKES_ANSWER => Some(OpSpec::APP),
            ops::CHECKS_LESSONS_LIST => Some(OpSpec::AGENT_READ),
            ops::CHECKS_LESSONS_SET => Some(OpSpec::APP),
            ops::CHECKS_EVALS_LIST => Some(OpSpec::AGENT_READ),
            ops::CHECKS_EVALS_SHOW => Some(OpSpec::AGENT_READ),
            ops::CHECKS_EVALS_RUN => Some(OpSpec::AGENT_ACTS),
            ops::CHECKS_EVALS_STOP => Some(OpSpec::AGENT_ACTS),
            ops::CHECKS_UPGRADES_LIST => Some(OpSpec::AGENT_READ),
            ops::CHECKS_UPGRADES_START | ops::CHECKS_UPGRADES_PULL => Some(OpSpec::AGENT_ACTS),
            ops::CHECKS_UPGRADES_ANSWER => Some(OpSpec::APP),
            ops::CHECKS_GATE_REQUEST => Some(OpSpec::AGENT_HOOK),
            ops::CHECKS_CONFIG_APPROVE | ops::CHECKS_GATE_SET | ops::CHECKS_GATE_PAUSE => {
                Some(OpSpec::APP)
            }
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::CHECKS_CONFIG_GET => self.config_op(args),
            ops::CHECKS_CI => self.ci_op(args),
            ops::CHECKS_CONFIG_APPROVE => self.approve_op(caller, args),
            ops::CHECKS_NIGHTLY_STATUS => self.nightly_status(args),
            ops::CHECKS_NIGHTLY_RUN_NOW => self.nightly_run(caller, args),
            ops::CHECKS_NIGHTLY_WINDOW => self.nightly_window(caller, args),
            ops::CHECKS_RUN => self.run_op(args),
            ops::CHECKS_GATE_REQUEST => self.gate_request(caller, args),
            ops::CHECKS_GATE_STATUS => self.gate_status(args),
            ops::CHECKS_QUEUE => self.queue_op(args),
            ops::CHECKS_GATE_SET => self.gate_set(args),
            ops::CHECKS_GATE_PAUSE => self.gate_pause(args),
            ops::CHECKS_MISTAKES_LIST => self.mistakes_list_for(caller, args),
            ops::CHECKS_MISTAKES_PROPOSE => self.mistake_for(caller, args, false),
            ops::CHECKS_MISTAKES_RECORD => self.mistake_for(caller, args, true),
            ops::CHECKS_MISTAKES_ANSWER => self.mistakes_answer(args),
            ops::CHECKS_LESSONS_LIST => self.lessons_list(args),
            ops::CHECKS_LESSONS_SET => self.lessons_set(args),
            ops::CHECKS_EVALS_LIST => self.evals_list(args),
            ops::CHECKS_EVALS_SHOW => self.evals_show(args),
            ops::CHECKS_EVALS_RUN => self.evals_run(caller, args),
            ops::CHECKS_EVALS_STOP => self.evals_stop(args),
            ops::CHECKS_UPGRADES_LIST => self.upgrades_list(args),
            ops::CHECKS_UPGRADES_START => self.upgrades_start(args),
            ops::CHECKS_UPGRADES_ANSWER => self.upgrades_answer(args),
            ops::CHECKS_UPGRADES_PULL => self.upgrades_pull(args),
            ops::CHECKS_SCAN => self.scan_op(args),
            ops::CHECKS_SCORECARD => self.scorecard_op(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "ops_tests.rs"]
mod checks_ops_tests;
