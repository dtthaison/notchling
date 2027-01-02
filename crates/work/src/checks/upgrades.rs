use super::catalogue::{item_def, Src};
use super::ledger::{BuildState, Builder};
use super::model::{ItemState, Scorecard, Stack};
use super::setup_branch::{at_work, lost, Base, Held};
use notchling_locale as t;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const RAW: &str = include_str!("../../data/checks-upgrades.json");
pub const VERSION: u32 = 1;
pub const FILE: &str = "checks/upgrades.json";
pub const ANY: &str = "any";
pub const SIZES: [&str; 3] = ["S", "M", "L"];
pub const MAX_BRIEF: usize = 600;
pub const MAX_ROWS: usize = 2_000;
pub const ASK_MS: i64 = 14 * 86_400_000;

pub fn startable(row: &Row) -> Result<(), String> {
    match row.state {
        JobState::Running => Err(t::settings::checks_upgrades_busy().to_string()),
        JobState::Filled | JobState::Landed => Err(t::settings::checks_upgrades_done().to_string()),
        _ => Ok(()),
    }
}

fn asked_out(row: &Row, now_ms: i64) -> bool {
    row.state == JobState::Asked && now_ms - row.updated_ms >= ASK_MS
}
pub const BRANCH_PREFIX: &str = "agent/checks-";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub id: String,
    pub stack: String,
    pub item: String,
    pub size: String,
    #[serde(default = "first_rev")]
    pub rev: u32,
    pub brief: String,
    pub accept: Vec<String>,
}

pub fn first_rev() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalogue {
    pub version: u32,
    pub jobs: Vec<Job>,
}

pub fn stack_of(job: &Job) -> Option<Option<Stack>> {
    if job.stack == ANY {
        return Some(None);
    }
    Stack::ALL
        .iter()
        .find(|s| s.id() == job.stack)
        .map(|s| Some(*s))
}

pub fn has_detector(job: &Job) -> bool {
    let (Some(def), Some(stack)) = (item_def(&job.item), stack_of(job)) else {
        return false;
    };
    def.rules.iter().any(|rule| {
        !matches!(rule.src, Src::Later)
            && (stack.is_none() || rule.stack.is_none() || rule.stack == stack)
    })
}

fn plain_id(id: &str) -> bool {
    let Some((family, name)) = id.split_once('.') else {
        return false;
    };
    let ok = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    ok(family) && ok(name) && id.len() <= 48
}

pub fn validate(catalogue: &Catalogue) -> Vec<String> {
    let mut errors = Vec::new();
    if catalogue.version != VERSION {
        errors.push(format!("version is {}, not {VERSION}", catalogue.version));
    }
    if catalogue.jobs.is_empty() {
        errors.push("no jobs".to_string());
    }
    let mut seen = BTreeSet::new();
    for job in &catalogue.jobs {
        let id = &job.id;
        if !plain_id(id) {
            errors.push(format!("{id}: the id is not family.name in lower case"));
        }
        if !seen.insert(id.clone()) {
            errors.push(format!("{id}: listed twice"));
        }
        if stack_of(job).is_none() {
            errors.push(format!("{id}: unknown stack {}", job.stack));
        }
        if item_def(&job.item).is_none() {
            errors.push(format!("{id}: unknown item {}", job.item));
        } else if !has_detector(job) {
            errors.push(format!(
                "{id}: no detector finds {} for {}",
                job.item, job.stack
            ));
        }
        if job.rev == 0 {
            errors.push(format!("{id}: rev starts at 1"));
        }
        if !SIZES.contains(&job.size.as_str()) {
            errors.push(format!("{id}: size {} is not S, M or L", job.size));
        }
        if !job.brief.contains("{project}") || job.brief.chars().count() > MAX_BRIEF {
            errors.push(format!(
                "{id}: the brief names {{project}} and stays under {MAX_BRIEF} characters"
            ));
        }
        if job.accept.is_empty() || job.accept.iter().any(|a| a.trim().is_empty()) {
            errors.push(format!("{id}: no acceptance checks"));
        }
    }
    errors
}

pub fn parse(text: &str) -> Result<Catalogue, String> {
    let catalogue: Catalogue = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let errors = validate(&catalogue);
    if errors.is_empty() {
        Ok(catalogue)
    } else {
        Err(errors.join("; "))
    }
}

#[cfg(any(test, feature = "testkit"))]
pub mod testkit {
    use super::{jobs, Job};
    use std::cell::Cell;

    thread_local! {
        static RAISED: Cell<Option<&'static [Job]>> = const { Cell::new(None) };
    }

    pub struct Raised;

    impl Drop for Raised {
        fn drop(&mut self) {
            RAISED.set(None);
        }
    }

    pub fn raise(id: &str, rev: u32) -> Raised {
        let mut raised = jobs().to_vec();
        for job in raised.iter_mut().filter(|job| job.id == id) {
            job.rev = rev;
        }
        RAISED.set(Some(Vec::leak(raised)));
        Raised
    }

    pub(super) fn raised() -> Option<&'static [Job]> {
        RAISED.get()
    }
}

pub fn jobs() -> &'static [Job] {
    #[cfg(any(test, feature = "testkit"))]
    if let Some(raised) = testkit::raised() {
        return raised;
    }
    static JOBS: OnceLock<Vec<Job>> = OnceLock::new();
    JOBS.get_or_init(|| parse(RAW).map(|c| c.jobs).unwrap_or_default())
}

pub fn job(id: &str) -> Option<&'static Job> {
    jobs().iter().find(|j| j.id == id)
}

fn merge(states: &[ItemState]) -> ItemState {
    let live: Vec<ItemState> = states
        .iter()
        .copied()
        .filter(|s| *s != ItemState::NotApplicable)
        .collect();
    if live.is_empty() {
        ItemState::NotApplicable
    } else if live.iter().all(|s| *s == ItemState::Present) {
        ItemState::Present
    } else if live
        .iter()
        .any(|s| matches!(s, ItemState::Present | ItemState::Partial))
    {
        ItemState::Partial
    } else {
        ItemState::Missing
    }
}

pub fn packages_for(job: &Job, card: &Scorecard) -> Vec<String> {
    let Some(Some(stack)) = stack_of(job) else {
        return Vec::new();
    };
    card.packages
        .iter()
        .filter(|p| p.stack == stack)
        .filter(|p| {
            p.items
                .iter()
                .any(|i| i.item == job.item && i.state != ItemState::Present)
        })
        .map(|p| p.path.clone())
        .collect()
}

pub fn item_state(job: &Job, card: &Scorecard) -> ItemState {
    let per_package = item_def(&job.item).is_some_and(|d| !d.repo);
    if let (true, Some(Some(stack))) = (per_package, stack_of(job)) {
        let states: Vec<ItemState> = card
            .packages
            .iter()
            .filter(|p| p.stack == stack)
            .filter_map(|p| p.items.iter().find(|i| i.item == job.item))
            .map(|i| i.state)
            .collect();
        return merge(&states);
    }
    card.layers
        .iter()
        .flat_map(|l| &l.items)
        .find(|i| i.item == job.item)
        .map(|i| i.state)
        .unwrap_or(ItemState::NotApplicable)
}

pub fn unsure<'a>(job: &Job, card: &'a Scorecard) -> Option<&'a str> {
    let items = card.layers.iter().flat_map(|l| &l.items);
    let mut of_it = items.filter(|i| i.item == job.item);
    of_it.find_map(|i| i.unsure.as_deref())
}

pub fn fits(job: &Job, card: &Scorecard) -> bool {
    unsure(job, card).is_none()
        && matches!(
            item_state(job, card),
            ItemState::Missing | ItemState::Partial
        )
}

pub fn fitting(card: &Scorecard) -> Vec<&'static Job> {
    jobs().iter().filter(|j| fits(j, card)).collect()
}

pub fn flipped(before: ItemState, job: &Job, after: &Scorecard) -> bool {
    before != ItemState::Present && item_state(job, after) == ItemState::Present
}

pub fn branch_for(job: &str) -> String {
    let slug: String = job
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    format!("{BRANCH_PREFIX}{slug}")
}

pub fn brief(job: &Job, project: &str, packages: &[String], map: Option<&str>) -> String {
    let mut lines = vec![job.brief.replace("{project}", project)];
    if !packages.is_empty() {
        lines.push(t::inbox::upgrade_brief_packages(&packages.join(", ")));
    }
    lines.push(String::new());
    lines.push(t::inbox::upgrade_brief_accept().to_string());
    for accept in &job.accept {
        lines.push(format!("- {accept}"));
    }
    lines.push(t::inbox::upgrade_brief_full().to_string());
    lines.push(t::inbox::upgrade_brief_flip(&job.item));
    lines.push(String::new());
    lines.push(t::inbox::upgrade_brief_commit().to_string());
    if let Some(map) = map {
        lines.push(t::inbox::upgrade_brief_map(map));
    }
    lines.join("\n")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Asked,
    Running,
    Failed,
    Unfilled,
    Filled,
    Landed,
    Declined,
}

impl JobState {
    pub fn as_str(self) -> &'static str {
        match self {
            JobState::Asked => "asked",
            JobState::Running => "running",
            JobState::Failed => "failed",
            JobState::Unfilled => "unfilled",
            JobState::Filled => "filled",
            JobState::Landed => "landed",
            JobState::Declined => "declined",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub project: String,
    pub job: String,
    pub item: String,
    pub state: JobState,
    pub before: ItemState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<ItemState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builder: Option<Builder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_url: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_sets: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<Unread>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Base>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<Kept>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alone: bool,
    pub updated_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unread {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

impl Row {
    pub fn to_judge(&self) -> bool {
        self.state == JobState::Failed && self.unread.is_some()
    }
}

pub fn pullable(row: &Row) -> Result<String, String> {
    if row.state != JobState::Filled {
        return Err(t::settings::checks_upgrades_not_filled().to_string());
    }
    let builder = row
        .builder
        .as_ref()
        .ok_or_else(|| t::settings::checks_upgrades_not_filled().to_string())?;
    if builder.pull.is_some() {
        return Err(t::settings::checks_upgrades_pull_open().to_string());
    }
    builder
        .head
        .clone()
        .ok_or_else(|| t::settings::checks_upgrades_not_filled().to_string())
}

pub struct Outcome {
    pub code: i32,
    pub head: Option<String>,
    pub error: Option<String>,
    pub after: Option<Scorecard>,
    pub unread: Option<Unread>,
}

pub fn settle(row: &mut Row, job: &Job, outcome: Outcome, now_ms: i64) {
    row.updated_ms = now_ms;
    row.after = outcome.after.as_ref().map(|card| item_state(job, card));
    let filled = outcome
        .after
        .as_ref()
        .is_some_and(|card| flipped(row.before, job, card));
    row.unread = outcome.unread;
    row.state = if outcome.code != 0 || row.unread.is_some() {
        JobState::Failed
    } else if filled {
        JobState::Filled
    } else {
        JobState::Unfilled
    };
    row.error = match (&row.unread, row.state) {
        (Some(_), _) => outcome.error.clone(),
        (None, JobState::Filled) => row.base.as_ref().and_then(Base::note),
        _ => None,
    };
    if let Some(builder) = row.builder.as_mut() {
        builder.code = Some(outcome.code);
        builder.head = outcome.head;
        builder.state = if row.state == JobState::Filled {
            BuildState::Done
        } else {
            BuildState::Failed
        };
        builder.error = match row.state {
            JobState::Failed => outcome.error,
            JobState::Unfilled => outcome
                .error
                .or_else(|| Some(t::settings::checks_upgrades_unflipped(&job.item))),
            _ => None,
        };
    }
}

fn settle_on(
    row: &mut Row,
    others: &BTreeMap<String, Row>,
    job: &Job,
    outcome: Outcome,
    now_ms: i64,
) {
    let after = outcome.after.as_ref();
    let missing = after.and_then(|card| lost(row, others.values(), card));
    settle(row, job, outcome, now_ms);
    let Some(why) = missing.filter(|_| row.state == JobState::Filled) else {
        return;
    };
    row.state = JobState::Unfilled;
    row.error = None;
    if let Some(builder) = row.builder.as_mut() {
        builder.state = BuildState::Failed;
        builder.error = Some(why);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotStarted {
    Behind,
    Refused(String),
    Store(String),
}

impl std::fmt::Display for NotStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotStarted::Behind => f.write_str(t::settings::checks_upgrades_behind()),
            NotStarted::Refused(why) | NotStarted::Store(why) => f.write_str(why),
        }
    }
}

static LOCK: Mutex<()> = Mutex::new(());

pub struct Jobs {
    path: PathBuf,
}

fn row_id(project: &str, job: &str) -> String {
    format!("{project}\u{1f}{job}")
}

fn among<F>(
    rows: &mut BTreeMap<String, Row>,
    project: &str,
    job: &Job,
    change: F,
) -> Result<Row, String>
where
    F: FnOnce(&mut Row, &mut BTreeMap<String, Row>) -> Result<(), String>,
{
    let id = row_id(project, &job.id);
    if !rows.contains_key(&id) && rows.len() >= MAX_ROWS {
        let oldest = rows
            .iter()
            .filter(|(_, r)| r.state != JobState::Running)
            .min_by_key(|(_, r)| r.updated_ms)
            .map(|(id, _)| id.clone());
        if let Some(oldest) = oldest {
            rows.remove(&oldest);
        }
    }
    let mut row = rows.remove(&id).unwrap_or_else(|| Row {
        project: project.to_string(),
        job: job.id.clone(),
        item: job.item.clone(),
        state: JobState::Asked,
        before: ItemState::Missing,
        after: None,
        card: None,
        builder: None,
        error: None,
        pull_url: None,
        changed_sets: Vec::new(),
        unread: None,
        setup: None,
        base: None,
        also: Vec::new(),
        alone: false,
        updated_ms: 0,
    });
    change(&mut row, rows)?;
    rows.insert(id, row.clone());
    Ok(row)
}

impl Jobs {
    pub fn new(data_dir: &Path) -> Jobs {
        Jobs {
            path: data_dir.join(FILE),
        }
    }

    fn guard(&self) -> std::sync::MutexGuard<'_, ()> {
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn load(&self) -> Result<BTreeMap<String, Row>, String> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(e.to_string()),
        };
        let rows: Vec<Row> = serde_json::from_slice(&bytes)
            .map_err(|e| format!("{} does not parse, left as it is: {e}", self.path.display()))?;
        Ok(rows
            .into_iter()
            .map(|r| (row_id(&r.project, &r.job), r))
            .collect())
    }

    fn write(&self, rows: &BTreeMap<String, Row>) -> Result<(), String> {
        let dir = self
            .path
            .parent()
            .ok_or_else(|| "no folder for upgrade jobs".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let list: Vec<&Row> = rows.values().collect();
        let text = serde_json::to_vec_pretty(&list).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    pub fn read(&self, project: Option<&str>) -> Result<Vec<Row>, String> {
        let _held = self.guard();
        Ok(self
            .load()?
            .into_values()
            .filter(|r| project.is_none_or(|p| r.project == p))
            .collect())
    }

    pub fn rows(&self, project: Option<&str>) -> Vec<Row> {
        self.read(project).unwrap_or_default()
    }

    pub fn get(&self, project: &str, job: &str) -> Option<Row> {
        let _held = self.guard();
        self.load().ok()?.remove(&row_id(project, job))
    }

    pub fn claim(&self, project: &str, job: &str, setup: &str) -> Result<(), String> {
        let _held = self.guard();
        let mut rows = self.load()?;
        match rows.get_mut(&row_id(project, job)) {
            Some(row) if row.setup.as_deref() != Some(setup) => {
                row.join(Some(setup.to_string()));
                self.write(&rows)
            }
            _ => Ok(()),
        }
    }

    pub fn queued(&self, project: &str, job: &str) -> Result<(), String> {
        let _held = self.guard();
        let mut rows = self.load()?;
        match rows.get_mut(&row_id(project, job)) {
            Some(row) if row.state == JobState::Asked => {
                row.state = JobState::Unfilled;
                self.write(&rows)
            }
            _ => Ok(()),
        }
    }

    pub fn put<F>(&self, project: &str, job: &Job, change: F) -> Result<Row, String>
    where
        F: FnOnce(&mut Row) -> Result<(), String>,
    {
        self.put_among(project, job, |row, _| change(row))
    }

    fn put_among<F>(&self, project: &str, job: &Job, change: F) -> Result<Row, String>
    where
        F: FnOnce(&mut Row, &mut BTreeMap<String, Row>) -> Result<(), String>,
    {
        let _held = self.guard();
        let mut rows = self.load()?;
        let row = among(&mut rows, project, job, change)?;
        self.write(&rows)?;
        Ok(row)
    }

    pub fn ask(
        &self,
        project: &str,
        job: &Job,
        before: ItemState,
        now_ms: i64,
    ) -> Result<Row, String> {
        self.put(project, job, |row| {
            startable(row)?;
            if row.to_judge() {
                return Err(row.error.clone().unwrap_or_default());
            }
            if row.state == JobState::Asked && row.card.is_some() && !asked_out(row, now_ms) {
                return Err(t::settings::checks_upgrades_open().to_string());
            }
            row.state = JobState::Asked;
            row.error = None;
            row.before = before;
            row.after = None;
            row.updated_ms = now_ms;
            Ok(())
        })
    }

    pub fn start_with<F>(
        &self,
        project: &str,
        job: &Job,
        before: ItemState,
        now_ms: i64,
        put_off: impl FnOnce(&Row) -> bool,
        plan: F,
    ) -> Result<Row, NotStarted>
    where
        F: FnOnce(&mut Row) -> Builder,
    {
        let mut refused = false;
        let mut behind = false;
        let started = self.put_among(project, job, |row, others| {
            let may = match put_off(row) {
                true => Err(t::settings::checks_upgrades_put_off().to_string()),
                false => startable(row),
            };
            refused = may.is_err();
            may?;
            row.error = None;
            row.unread = None;
            row.base = None;
            row.pull_url = None;
            row.changed_sets.clear();
            let builder = plan(row);
            let setup = row.setup.as_deref();
            behind = setup.is_some_and(|setup| at_work(others.values(), project, setup));
            if behind {
                return Err(String::new());
            }
            row.state = if builder.state == BuildState::Running {
                JobState::Running
            } else {
                JobState::Failed
            };
            row.before = before;
            row.after = None;
            row.builder = Some(builder);
            row.updated_ms = now_ms;
            Ok(())
        });
        started.map_err(|why| match (behind, refused) {
            (true, _) => NotStarted::Behind,
            (_, true) => NotStarted::Refused(why),
            _ => NotStarted::Store(why),
        })
    }

    pub fn undo_start(
        &self,
        project: &str,
        job: &Job,
        branch: &str,
        before: Option<Row>,
    ) -> Result<(), String> {
        let _held = self.guard();
        let mut rows = self.load()?;
        let id = row_id(project, &job.id);
        let started = rows.get(&id).is_some_and(|row| {
            row.state == JobState::Running
                && row.builder.as_ref().is_some_and(|b| b.branch == branch)
        });
        if !started {
            return Err(t::settings::checks_upgrades_taken().to_string());
        }
        match before {
            Some(before) => rows.insert(id, before),
            None => rows.remove(&id),
        };
        self.write(&rows)
    }

    pub fn decline(
        &self,
        project: &str,
        job: &Job,
        now_ms: i64,
    ) -> Result<(Row, Vec<String>), String> {
        let mut with_it = Vec::new();
        let row = self.put_among(project, job, |row, others| {
            match row.state {
                JobState::Asked | JobState::Failed | JobState::Unfilled | JobState::Declined => {}
                JobState::Running => return Err(t::settings::checks_upgrades_busy().to_string()),
                JobState::Filled if row.pull().is_some() => {
                    let on_it = |other: &&mut Row| {
                        let same = other.project == row.project && other.pull() == row.pull();
                        same && other.state == JobState::Filled
                    };
                    for other in others.values_mut().filter(on_it) {
                        other.state = JobState::Declined;
                        other.updated_ms = now_ms;
                        with_it.push(other.job.clone());
                    }
                }
                JobState::Filled | JobState::Landed => {
                    return Err(t::settings::checks_upgrades_not_declinable().to_string())
                }
            }
            row.state = JobState::Declined;
            row.unread = None;
            row.updated_ms = now_ms;
            Ok(())
        })?;
        Ok((row, with_it))
    }

    pub fn put_aside(
        &self,
        projects: &[String],
        job: &Job,
        now_ms: i64,
    ) -> Result<Vec<Row>, String> {
        let _held = self.guard();
        let mut rows = self.load()?;
        let mut aside = Vec::new();
        for project in projects {
            aside.push(among(&mut rows, project, job, |row, _| {
                if row.busy() {
                    return Err(t::settings::checks_upgrades_busy().to_string());
                }
                if row.state == JobState::Filled && row.pull().is_some() {
                    return Err(t::settings::checks_upgrades_pull_open().to_string());
                }
                if row.state != JobState::Landed {
                    row.state = JobState::Declined;
                    row.updated_ms = now_ms;
                }
                Ok(())
            })?);
        }
        self.write(&rows)?;
        Ok(aside)
    }

    pub fn refuse(
        &self,
        project: &str,
        job: &Job,
        error: &str,
        now_ms: i64,
    ) -> Result<Row, String> {
        self.put(project, job, |row| {
            if row.state == JobState::Running {
                return Err(t::settings::checks_upgrades_busy().to_string());
            }
            row.state = JobState::Failed;
            row.error = Some(error.to_string());
            row.updated_ms = now_ms;
            Ok(())
        })
    }

    pub fn set_card(&self, project: &str, job: &Job, card: &str) -> Result<Row, String> {
        self.put(project, job, |row| {
            row.card = Some(card.to_string());
            Ok(())
        })
    }

    pub fn finish(
        &self,
        project: &str,
        job: &Job,
        branch: &str,
        outcome: Outcome,
        now_ms: i64,
    ) -> Result<Row, String> {
        self.put_among(project, job, |row, others| {
            if row.builder.as_ref().is_none_or(|b| b.branch != branch) {
                return Err(t::settings::checks_upgrades_taken().to_string());
            }
            settle_on(row, others, job, outcome, now_ms);
            Ok(())
        })
    }

    pub fn judged(
        &self,
        project: &str,
        job: &Job,
        branch: &str,
        outcome: Outcome,
        now_ms: i64,
    ) -> Result<Row, String> {
        self.put_among(project, job, |row, others| {
            if !row.to_judge() || row.builder.as_ref().is_none_or(|b| b.branch != branch) {
                return Err(t::settings::checks_upgrades_taken().to_string());
            }
            settle_on(row, others, job, outcome, now_ms);
            Ok(())
        })
    }

    pub fn opened(
        &self,
        project: &str,
        job: &Job,
        head: &str,
        pull: (u64, &str),
        changed_sets: Vec<String>,
        now_ms: i64,
    ) -> Result<Row, String> {
        let _held = self.guard();
        let mut rows = self.load()?;
        let note = |row: &mut Row| {
            if let Some(builder) = row.builder.as_mut() {
                builder.pull = Some(pull.0);
            }
            row.pull_url = Some(pull.1.to_string());
            row.error = row.base.as_ref().and_then(Base::note);
            row.updated_ms = now_ms;
        };
        let row = rows
            .get_mut(&row_id(project, &job.id))
            .ok_or_else(|| t::settings::checks_upgrades_not_filled().to_string())?;
        if pullable(row)? != head {
            return Err(t::settings::checks_upgrades_taken().to_string());
        }
        note(row);
        row.changed_sets = changed_sets;
        let out = row.clone();
        for held in out.holds() {
            let on_it = rows
                .get_mut(&row_id(project, &held.job))
                .filter(|row| row.is(held) && pullable(row).is_ok());
            if let Some(row) = on_it {
                note(row);
            }
        }
        self.write(&rows)?;
        Ok(out)
    }

    pub fn expire_asked(&self, now_ms: i64) -> Result<usize, String> {
        let _held = self.guard();
        let mut rows = self.load()?;
        let mut expired = 0;
        for row in rows.values_mut().filter(|r| asked_out(r, now_ms)) {
            row.state = JobState::Declined;
            row.error = Some(t::settings::checks_upgrades_expired().to_string());
            row.updated_ms = now_ms;
            expired += 1;
        }
        if expired > 0 {
            self.write(&rows)?;
        }
        Ok(expired)
    }

    pub fn stop_running(&self, reason: &str) -> Result<usize, String> {
        let _held = self.guard();
        let mut rows = self.load()?;
        let mut stopped = 0;
        for row in rows.values_mut().filter(|r| r.state == JobState::Running) {
            row.state = JobState::Failed;
            row.error = None;
            if let Some(builder) = row.builder.as_mut() {
                builder.state = BuildState::Failed;
                builder.error = Some(reason.to_string());
            }
            stopped += 1;
        }
        if stopped > 0 {
            self.write(&rows)?;
        }
        Ok(stopped)
    }

    pub fn landed(
        &self,
        same_project: &dyn Fn(&str) -> bool,
        members: &[(u64, String)],
        now_ms: i64,
    ) -> Result<Vec<Row>, String> {
        let _held = self.guard();
        let mut rows = self.load()?;
        let mut landed = Vec::new();
        let ready = |row: &Row| row.state == JobState::Filled;
        let merged = |row: &Row| {
            let head = row.builder.as_ref()?.head.as_ref()?;
            let found = members.iter().find(|(n, h)| {
                let its_head = h.len() >= 7 && head.starts_with(h.as_str());
                row.pull() == Some(*n) || (ready(row) && its_head)
            });
            found.map(|(number, _)| *number)
        };
        let waits = |row: &Row| row.state != JobState::Landed && same_project(&row.project);
        let under: Vec<(String, Held, u64)> = rows
            .values()
            .filter(|row| waits(row))
            .filter_map(|row| merged(row).map(|number| (row, number)))
            .flat_map(|(row, number)| {
                let held = row.holds().iter().cloned();
                held.map(move |held| (row.project.clone(), held, number))
            })
            .collect();
        let links: Vec<(String, u64, String)> = rows
            .values()
            .filter_map(|row| Some((row.project.clone(), row.pull()?, row.pull_url.clone()?)))
            .collect();
        for row in rows.values_mut().filter(|row| waits(row)) {
            let on_it = || {
                let on = |(project, held, _): &&(String, Held, u64)| {
                    *project == row.project && row.is(held)
                };
                under.iter().find(on).map(|(_, _, number)| *number)
            };
            let Some(number) = merged(row).or_else(on_it) else {
                continue;
            };
            if row.pull().is_some_and(|old| old != number) {
                let its = |(project, n, _): &&(String, u64, String)| {
                    *project == row.project && *n == number
                };
                row.pull_url = links.iter().find(its).map(|(_, _, link)| link.clone());
            }
            if let Some(builder) = row.builder.as_mut() {
                builder.pull = Some(number);
            }
            row.error = row.base.as_ref().and_then(Base::note);
            row.state = JobState::Landed;
            row.updated_ms = now_ms;
            landed.push(row.clone());
        }
        if !landed.is_empty() {
            self.write(&rows)?;
        }
        Ok(landed)
    }
}

pub fn job_json(job: &Job) -> serde_json::Value {
    serde_json::json!({
        "id": job.id,
        "stack": job.stack,
        "item": job.item,
        "size": job.size,
        "accept": job.accept,
    })
}

#[path = "upgrades_fold.rs"]
mod fold;
pub use fold::{Folded, Kept};

#[cfg(test)]
#[path = "upgrades_tests.rs"]
mod upgrades_tests;
