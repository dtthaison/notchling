use super::budget::Budget;
use super::release_config::{self, Floor, Release};
use crate::github::types::hash_text;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fmt;

pub const FILE: &str = ".notchling/delivery.json";
pub const VERSION: u32 = 1;
pub const MAX_BYTES: usize = 64 * 1024;
pub const MAX_PHASE: u8 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    TooLarge,
    Unreadable(String),
    Version(u32),
    Unknown(String),
    Invalid {
        field: &'static str,
        why: &'static str,
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::TooLarge => write!(f, "{FILE} is larger than {} KB", MAX_BYTES / 1024),
            Problem::Unreadable(message) => write!(f, "{FILE} can't be read: {message}"),
            Problem::Version(found) => {
                write!(f, "{FILE} version {found} is not supported (use {VERSION})")
            }
            Problem::Unknown(path) => write!(f, "{FILE} has an unknown key: {path}"),
            Problem::Invalid { field, why } => write!(f, "{FILE}: {field} {why}"),
        }
    }
}

impl std::error::Error for Problem {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub version: u32,
    #[serde(default = "default_branch")]
    pub branch: String,
    #[serde(default = "default_main")]
    pub main: String,
    #[serde(default)]
    pub phase: u8,
    #[serde(default)]
    pub approvers: Vec<String>,
    #[serde(default)]
    pub reviewer_app: Option<String>,
    #[serde(default)]
    pub author_apps: Vec<String>,
    #[serde(default)]
    pub delivery_app_id: Option<String>,
    #[serde(default)]
    pub delivery_app_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verifier_app_id: Option<String>,
    #[serde(default)]
    pub tiers: Tiers,
    #[serde(default)]
    pub capabilities: Capabilities,
    #[serde(default)]
    pub size: Size,
    #[serde(default)]
    pub bug_repro: BugRepro,
    #[serde(default)]
    pub checks: Checks,
    #[serde(default)]
    pub train: Train,
    #[serde(default)]
    pub quarantine: Quarantine,
    #[serde(default)]
    pub sampling: Sampling,
    #[serde(default)]
    pub runners: Runners,
    #[serde(default, skip_serializing_if = "Caps::is_unset")]
    pub caps: Caps,
    #[serde(default, skip_serializing_if = "Budget::is_unset")]
    pub budget: Budget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_feed: Option<String>,
    #[serde(default, skip_serializing_if = "Release::is_unset")]
    pub release: Release,
    #[serde(default, skip_serializing_if = "Floor::is_unset")]
    pub floor: Floor,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Caps {
    pub merges_per_day: u32,
    pub lines_per_day: u32,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Caps {
    pub fn is_unset(&self) -> bool {
        self.merges_per_day == 0 && self.lines_per_day == 0 && self.extra.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Tiers {
    pub t2: Vec<String>,
    pub t0: Vec<String>,
    pub t0_new_only: Vec<String>,
    pub t1: Vec<String>,
    pub tests: Vec<String>,
    pub generated: Vec<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Capabilities {
    pub t2: Vec<String>,
    pub t1_with_ack: Vec<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Size {
    pub t0_lines: u32,
    pub t1_lines: u32,
    pub t1_files: u32,
    pub t1_commits: u32,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for Size {
    fn default() -> Size {
        Size {
            t0_lines: 300,
            t1_lines: 400,
            t1_files: 20,
            t1_commits: 3,
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BugRepro {
    pub issue_label: String,
    pub check: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for BugRepro {
    fn default() -> BugRepro {
        BugRepro {
            issue_label: "bug".into(),
            check: "repro".into(),
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Checks {
    pub pr: Vec<String>,
    pub train: Vec<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Train {
    pub batch: u32,
    pub max_batch: u32,
    pub timeout_minutes: u32,
    pub after_land: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for Train {
    fn default() -> Train {
        Train {
            batch: 1,
            max_batch: 1,
            timeout_minutes: 90,
            after_land: None,
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Quarantine {
    pub file: String,
    pub max: u32,
    pub days: u32,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for Quarantine {
    fn default() -> Quarantine {
        Quarantine {
            file: ".notchling/quarantine.json".into(),
            max: 15,
            days: 14,
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Sampling {
    pub per_day: u32,
    pub pause_if_unsampled_days: u32,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for Sampling {
    fn default() -> Sampling {
        Sampling {
            per_day: 5,
            pause_if_unsampled_days: 3,
            extra: BTreeMap::new(),
        }
    }
}

pub const GITHUB: &str = "github";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Runners {
    pub linux: Vec<String>,
    pub windows: Vec<String>,
    pub macos: Vec<String>,
    pub max_jobs: u32,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for Runners {
    fn default() -> Runners {
        Runners::hosted()
    }
}

impl Runners {
    pub fn hosted() -> Runners {
        let hosted = || vec![GITHUB.to_string()];
        Runners {
            linux: hosted(),
            windows: hosted(),
            macos: hosted(),
            max_jobs: 2,
            extra: BTreeMap::new(),
        }
    }

    pub fn suggested(private: bool) -> Runners {
        let mut runners = Runners::hosted();
        let own = |os: &str| vec!["self-hosted".to_string(), os.to_string()];
        runners.macos = own("macos");
        if private {
            runners.linux = own("linux");
            runners.windows = own("windows");
        }
        runners
    }
}

fn default_branch() -> String {
    "main".into()
}

fn default_main() -> String {
    "release".into()
}

impl Config {
    pub fn defaults() -> Config {
        Config {
            version: VERSION,
            branch: default_branch(),
            main: default_main(),
            phase: 0,
            approvers: Vec::new(),
            reviewer_app: None,
            author_apps: Vec::new(),
            delivery_app_id: None,
            verifier_app_id: None,
            delivery_app_key: None,
            tiers: Tiers::default(),
            capabilities: Capabilities::default(),
            size: Size::default(),
            bug_repro: BugRepro::default(),
            checks: Checks::default(),
            train: Train::default(),
            quarantine: Quarantine::default(),
            sampling: Sampling::default(),
            runners: Runners::default(),
            caps: Caps::default(),
            budget: Budget::default(),
            release_feed: None,
            release: Release::default(),
            floor: Floor::default(),
            extra: BTreeMap::new(),
        }
    }

    pub fn unknown_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.extra.keys().cloned().collect();
        let sections = [
            ("tiers", &self.tiers.extra),
            ("capabilities", &self.capabilities.extra),
            ("size", &self.size.extra),
            ("bugRepro", &self.bug_repro.extra),
            ("checks", &self.checks.extra),
            ("train", &self.train.extra),
            ("quarantine", &self.quarantine.extra),
            ("sampling", &self.sampling.extra),
            ("runners", &self.runners.extra),
            ("budget", &self.budget.extra),
            ("release", &self.release.extra),
            ("floor", &self.floor.extra),
        ];
        for (name, extra) in sections {
            keys.extend(extra.keys().map(|key| format!("{name}.{key}")));
        }
        keys.sort();
        keys
    }
}

pub fn parse_raw(text: &str) -> Result<Config, Problem> {
    if text.len() > MAX_BYTES {
        return Err(Problem::TooLarge);
    }
    let config: Config = serde_json::from_str(text)
        .map_err(|e| Problem::Unreadable(e.to_string().chars().take(200).collect()))?;
    if config.version != VERSION {
        return Err(Problem::Version(config.version));
    }
    Ok(config)
}

pub fn parse_lenient(text: &str) -> Result<Config, Problem> {
    let config = parse_raw(text)?;
    validate_fields(&config)?;
    Ok(config)
}

pub fn parse(text: &str) -> Result<Config, Problem> {
    let config = parse_lenient(text)?;
    validate(&config)?;
    Ok(config)
}

pub fn validate(config: &Config) -> Result<(), Problem> {
    validate_fields(config)?;
    match config.unknown_keys().into_iter().next() {
        Some(path) => Err(Problem::Unknown(path)),
        None => Ok(()),
    }
}

pub fn validate_fields(config: &Config) -> Result<(), Problem> {
    if config.version != VERSION {
        return Err(Problem::Version(config.version));
    }
    identity(config)?;
    ensure(
        config.phase <= MAX_PHASE,
        "phase",
        "must be 0, 1, 2, 3 or 4",
    )?;
    apps(config)?;
    tiers(&config.tiers)?;
    capabilities(&config.capabilities)?;
    size(&config.size)?;
    bug_repro(&config.bug_repro)?;
    checks(&config.checks)?;
    train(&config.train)?;
    quarantine(&config.quarantine)?;
    sampling(&config.sampling)?;
    runners(&config.runners)?;
    config
        .budget
        .valid()
        .map_err(|(field, why)| Problem::Invalid { field, why })?;
    release_config::validate(
        config.release_feed.as_deref(),
        &config.release,
        &config.floor,
        crate::release::smoke::valid_machine,
        path_ok,
    )
    .map_err(|(field, why)| Problem::Invalid { field, why })
}

fn identity(config: &Config) -> Result<(), Problem> {
    ensure(
        branch_ok(&config.branch),
        "branch",
        "is not a valid branch name",
    )?;
    ensure(
        main_ok(&config.main),
        "main",
        "must be a short lowercase word",
    )
}

fn apps(config: &Config) -> Result<(), Problem> {
    ensure(
        (1..=20).contains(&config.approvers.len()),
        "approvers",
        "needs 1 to 20 GitHub logins",
    )?;
    ensure(
        config.approvers.iter().all(|a| login_ok(a)),
        "approvers",
        "has an entry that is not a GitHub login",
    )?;
    ensure(
        all_unique(config.approvers.iter().map(|a| a.to_lowercase())),
        "approvers",
        "lists a login twice",
    )?;
    if let Some(app) = &config.reviewer_app {
        ensure(bot_ok(app), "reviewerApp", "must look like name[bot]")?;
    }
    list(
        &config.author_apps,
        10,
        "authorApps",
        bot_ok,
        "has an entry that does not look like name[bot]",
    )?;
    delivery_app(config)
}

fn delivery_app(config: &Config) -> Result<(), Problem> {
    if let Some(id) = &config.verifier_app_id {
        ensure(
            (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()),
            "verifierAppId",
            "must be the App's number",
        )?;
    }
    if let Some(id) = &config.delivery_app_id {
        ensure(
            (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()),
            "deliveryAppId",
            "must be the App's number",
        )?;
    }
    if let Some(key) = &config.delivery_app_key {
        ensure(
            (1..=64).contains(&key.len())
                && !key.starts_with('-')
                && key
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
            "deliveryAppKey",
            "must be a Secret Vault entry name",
        )?;
    }
    ensure(
        config.verifier_app_id.is_none() || config.verifier_app_id != config.delivery_app_id,
        "verifierAppId",
        "must not be the delivery App",
    )?;
    ensure(
        config.delivery_app_id.is_some() == config.delivery_app_key.is_some(),
        "deliveryAppId",
        "and deliveryAppKey go together",
    )
}

fn tiers(tiers: &Tiers) -> Result<(), Problem> {
    let why = "has an entry that is not a relative glob";
    list(&tiers.t2, 500, "tiers.t2", glob_ok, why)?;
    list(&tiers.t0, 500, "tiers.t0", glob_ok, why)?;
    list(&tiers.t0_new_only, 500, "tiers.t0NewOnly", glob_ok, why)?;
    list(&tiers.t1, 500, "tiers.t1", glob_ok, why)?;
    list(&tiers.tests, 500, "tiers.tests", glob_ok, why)?;
    list(&tiers.generated, 500, "tiers.generated", glob_ok, why)
}

fn capabilities(capabilities: &Capabilities) -> Result<(), Problem> {
    let why = "has an entry that is not a CAP- name";
    list(&capabilities.t2, 50, "capabilities.t2", cap_ok, why)?;
    list(
        &capabilities.t1_with_ack,
        50,
        "capabilities.t1WithAck",
        cap_ok,
        why,
    )
}

fn size(size: &Size) -> Result<(), Problem> {
    within(size.t0_lines, 1, 100_000, "size.t0Lines")?;
    within(size.t1_lines, 1, 100_000, "size.t1Lines")?;
    within(size.t1_files, 1, 1000, "size.t1Files")?;
    within(size.t1_commits, 1, 1000, "size.t1Commits")?;
    ensure(
        size.t0_lines <= size.t1_lines,
        "size.t0Lines",
        "must not be more than size.t1Lines",
    )
}

fn bug_repro(bug_repro: &BugRepro) -> Result<(), Problem> {
    ensure(
        label_ok(&bug_repro.issue_label),
        "bugRepro.issueLabel",
        "is not a valid label",
    )?;
    ensure(
        name_ok(&bug_repro.check),
        "bugRepro.check",
        "is not a valid check name",
    )
}

fn checks(checks: &Checks) -> Result<(), Problem> {
    let why = "has an entry that is not a check name";
    list(&checks.pr, 50, "checks.pr", name_ok, why)?;
    list(&checks.train, 50, "checks.train", name_ok, why)?;
    ensure(
        all_unique(checks.pr.iter().cloned()),
        "checks.pr",
        "lists a check twice",
    )?;
    ensure(
        all_unique(checks.train.iter().cloned()),
        "checks.train",
        "lists a check twice",
    )
}

fn train(train: &Train) -> Result<(), Problem> {
    within(train.batch, 1, 50, "train.batch")?;
    within(train.max_batch, 1, 50, "train.maxBatch")?;
    ensure(
        train.max_batch >= train.batch,
        "train.maxBatch",
        "must be at least train.batch",
    )?;
    within(train.timeout_minutes, 1, 1440, "train.timeoutMinutes")?;
    if let Some(after) = &train.after_land {
        ensure(
            after.strip_prefix("wait-for:").is_some_and(name_ok),
            "train.afterLand",
            "must be wait-for: and a check name",
        )?;
    }
    Ok(())
}

fn quarantine(quarantine: &Quarantine) -> Result<(), Problem> {
    ensure(
        path_ok(&quarantine.file),
        "quarantine.file",
        "must be a relative path",
    )?;
    within(quarantine.max, 1, 1000, "quarantine.max")?;
    within(quarantine.days, 1, 90, "quarantine.days")
}

fn sampling(sampling: &Sampling) -> Result<(), Problem> {
    within(sampling.per_day, 0, 1000, "sampling.perDay")?;
    within(
        sampling.pause_if_unsampled_days,
        1,
        90,
        "sampling.pauseIfUnsampledDays",
    )
}

fn runners(runners: &Runners) -> Result<(), Problem> {
    let lanes = [
        ("runners.linux", &runners.linux),
        ("runners.windows", &runners.windows),
        ("runners.macos", &runners.macos),
    ];
    for (field, lane) in lanes {
        ensure((1..=8).contains(&lane.len()), field, "needs 1 to 8 labels")?;
        ensure(
            lane.iter().all(|label| runner_label_ok(label)),
            field,
            "has a label that is not valid",
        )?;
        ensure(
            all_unique(lane.iter().cloned()),
            field,
            "lists a label twice",
        )?;
        ensure(
            lane.len() == 1 || !lane.iter().any(|label| label == GITHUB),
            field,
            "mixes github with self-hosted labels",
        )?;
    }
    within(runners.max_jobs, 1, 64, "runners.maxJobs")
}

fn runner_label_ok(text: &str) -> bool {
    (1..=50).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn ensure(ok: bool, field: &'static str, why: &'static str) -> Result<(), Problem> {
    if ok {
        Ok(())
    } else {
        Err(Problem::Invalid { field, why })
    }
}

fn within(value: u32, low: u32, high: u32, field: &'static str) -> Result<(), Problem> {
    ensure((low..=high).contains(&value), field, "is out of range")
}

fn list(
    items: &[String],
    max: usize,
    field: &'static str,
    ok: fn(&str) -> bool,
    why: &'static str,
) -> Result<(), Problem> {
    ensure(items.len() <= max, field, "has too many entries")?;
    ensure(items.iter().all(|item| ok(item)), field, why)
}

fn all_unique(items: impl IntoIterator<Item = String>) -> bool {
    let mut seen = HashSet::new();
    items.into_iter().all(|item| seen.insert(item))
}

fn login_ok(text: &str) -> bool {
    (1..=39).contains(&text.len())
        && !text.starts_with('-')
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn bot_ok(text: &str) -> bool {
    text.strip_suffix("[bot]").is_some_and(login_ok)
}

fn path_ok(text: &str) -> bool {
    (1..=200).contains(&text.chars().count())
        && !text.chars().any(|c| c.is_control() || c == '\\')
        && !text
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
}

fn glob_ok(text: &str) -> bool {
    path_ok(text.strip_prefix('!').unwrap_or(text))
}

fn name_ok(text: &str) -> bool {
    (1..=100).contains(&text.len())
        && !text.starts_with(' ')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_. /-".contains(&b))
}

fn label_ok(text: &str) -> bool {
    (1..=50).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" :_./-".contains(&b))
}

fn cap_ok(text: &str) -> bool {
    text.strip_prefix("CAP-").is_some_and(|rest| {
        (1..=40).contains(&rest.len())
            && rest
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
    })
}

pub fn branch_ok(text: &str) -> bool {
    (1..=100).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
        && !text.starts_with('-')
        && !text.contains("..")
        && !text.ends_with('.')
        && !text
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(".lock"))
}

fn main_ok(text: &str) -> bool {
    let mut chars = text.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_lowercase());
    first_ok && text.len() <= 20 && chars.all(|c| c.is_ascii_lowercase() || c == '-')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Missing,
    Valid,
    Broken,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub config: Config,
    pub state: State,
    pub problem: Option<Problem>,
    pub hash: Option<String>,
}

pub fn load(text: Option<&str>) -> Loaded {
    let Some(text) = text else {
        return Loaded {
            config: Config::defaults(),
            state: State::Missing,
            problem: None,
            hash: None,
        };
    };
    let hash = Some(hash_text(text));
    match parse(text) {
        Ok(config) => Loaded {
            config,
            state: State::Valid,
            problem: None,
            hash,
        },
        Err(problem) => Loaded {
            config: Config::defaults(),
            state: State::Broken,
            problem: Some(problem),
            hash,
        },
    }
}
