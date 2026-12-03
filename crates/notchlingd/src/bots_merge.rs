use crate::bots_loop::Sweep;
use crate::bots_publish_config::app_login;
use crate::bots_reviews::shown;
use crate::inbox_ops::{InboxOps, Responder};
use notchling_engine::bots::BotStore;
use notchling_engine::github::{CheckSummary, Error, GitHub, Pull, Repo};
use notchling_engine::inbox::{outcome, Action, ActionId, Item, Kind, OutcomeState, State};
use notchling_engine::machines::runner::{Call, CommandResult, Runner, NOT_FOUND, TIMED_OUT};
use notchling_engine::machines::shell::{tool_path_in, TOOL_FOLDERS};
use notchling_locale as t;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

pub const ID_PREFIX: &str = "pr-merge:";
pub const EVERY_MS: i64 = 120_000;
const SHOWN_MAX: usize = 10;
const TITLE_CHARS: usize = 120;
const FAILING_SHOWN: usize = 3;
const WHY_CHARS: usize = 200;
const GH_TIMEOUT: Duration = Duration::from_secs(120);
const OTHER_BOTS: [&str; 4] = ["dependabot", "renovate", "github-actions", "copilot"];
const AUTO_OFF: [&str; 2] = ["auto merge is not allowed", "clean status"];

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
pub type Spawn = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

pub fn thread_spawn() -> Spawn {
    Arc::new(|job| {
        let _ = std::thread::Builder::new()
            .name("bots-merge".to_string())
            .spawn(job);
    })
}

pub trait Forge: Send + Sync {
    fn pulls(&self, repo: &Repo) -> Result<Vec<Pull>, Error>;
    fn files(&self, repo: &Repo, number: u64) -> Result<u64, Error>;
    fn checks(&self, repo: &Repo, sha: &str) -> Result<CheckSummary, Error>;
}

pub struct GhForge {
    github: Arc<dyn GitHub>,
}

impl GhForge {
    pub fn new(github: Arc<dyn GitHub>) -> GhForge {
        GhForge { github }
    }
}

const NO_REPLY: Error = Error::Unavailable("no reply from gh");

impl Forge for GhForge {
    fn pulls(&self, repo: &Repo) -> Result<Vec<Pull>, Error> {
        self.github.open_pulls(repo, None)?.fresh().ok_or(NO_REPLY)
    }

    fn files(&self, repo: &Repo, number: u64) -> Result<u64, Error> {
        let files = self
            .github
            .pull_files(repo, number, None)?
            .fresh()
            .ok_or(NO_REPLY)?;
        Ok(files.len() as u64)
    }

    fn checks(&self, repo: &Repo, sha: &str) -> Result<CheckSummary, Error> {
        self.github
            .check_runs(repo, sha, None)?
            .fresh()
            .ok_or(NO_REPLY)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checks {
    Passing,
    Running,
    Failing,
}

impl Checks {
    pub fn of(summary: &CheckSummary) -> Checks {
        if summary.failed > 0 {
            Checks::Failing
        } else if summary.all_green() {
            Checks::Passing
        } else {
            Checks::Running
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Checks::Passing => "passing",
            Checks::Running => "running",
            Checks::Failing => "failing",
        }
    }
}

pub fn opened_by_app(author: &str, login: Option<&str>) -> bool {
    let bare = |name: &str| {
        name.strip_suffix("[bot]")
            .unwrap_or(name)
            .to_ascii_lowercase()
    };
    if !author.ends_with("[bot]") {
        return false;
    }
    match login {
        Some(login) => bare(author) == bare(login),
        None => !OTHER_BOTS.contains(&bare(author).as_str()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub head: String,
    pub files: u64,
    pub checks: Checks,
    pub failing: Vec<String>,
}

impl Card {
    pub fn url(&self) -> String {
        format!("https://github.com/{}/pull/{}", self.repo, self.number)
    }

    pub fn item(&self, id: &str, created_ms: i64) -> Item {
        let files = t::bots::merge_files(self.files);
        let detail = if self.checks == Checks::Failing {
            let names = self
                .failing
                .iter()
                .take(FAILING_SHOWN)
                .map(|name| shown(name, TITLE_CHARS))
                .collect::<Vec<_>>()
                .join(", ");
            t::bots::merge_detail_failing(&self.repo, &names, &files)
        } else {
            let checks = match self.checks {
                Checks::Passing => t::bots::merge_checks_passing(),
                _ => t::bots::merge_checks_running(),
            };
            t::bots::merge_detail(&self.repo, checks, &files)
        };
        let open = Action {
            id: ActionId::Open,
            label: t::bots::merge_open().to_string(),
            primary: false,
        };
        let mut actions = Vec::new();
        if self.checks != Checks::Failing {
            actions.push(Action {
                id: ActionId::Done,
                label: t::bots::merge_approve().to_string(),
                primary: true,
            });
        }
        actions.push(open);
        Item {
            id: id.to_string(),
            kind: Kind::Notice,
            title: t::bots::merge_title(&self.number.to_string(), &self.title),
            detail,
            created_ms,
            actions,
            state: State::Open,
            open: Some(json!({
                "url": self.url(),
                "pr": {"repo": self.repo, "number": self.number, "head": self.head,
                       "checks": self.checks.word()}
            })),
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Open,
    Working,
    Queued,
    Failed,
}

struct Tracked {
    id: String,
    head: String,
    phase: Phase,
    created: i64,
    item: Item,
}

type Key = (String, u64);

#[derive(Clone, Debug)]
pub struct Target {
    pub project: String,
    pub repo: Repo,
    pub login: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    NoProject,
    WhichProject,
    NoPull,
    NotApp,
    Draft,
    Failing(Vec<String>),
    Github,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Ready {
    pub id: String,
    pub number: u64,
    pub checks: Checks,
    pub project: String,
}

struct Shown {
    id: String,
    card: Card,
}

pub struct MergeCards {
    me: Weak<MergeCards>,
    store: Arc<BotStore>,
    inbox: Arc<InboxOps>,
    forge: Arc<dyn Forge>,
    runner: Arc<dyn Runner>,
    folders: Vec<String>,
    spawn: Spawn,
    now: Clock,
    tracked: Mutex<HashMap<Key, Tracked>>,
    adopted: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct MergeResponder {
    cards: Weak<MergeCards>,
}

impl Responder for MergeResponder {
    fn answered(&self, item: &Item, action: ActionId) -> bool {
        action == ActionId::Done
            && self
                .cards
                .upgrade()
                .is_some_and(|cards| cards.start(&item.id))
    }
}

impl MergeCards {
    pub fn new(
        store: Arc<BotStore>,
        inbox: Arc<InboxOps>,
        forge: Arc<dyn Forge>,
        runner: Arc<dyn Runner>,
        spawn: Spawn,
        now: Clock,
    ) -> Arc<MergeCards> {
        MergeCards::with_folders(store, inbox, forge, runner, &TOOL_FOLDERS, spawn, now)
    }

    pub fn with_folders(
        store: Arc<BotStore>,
        inbox: Arc<InboxOps>,
        forge: Arc<dyn Forge>,
        runner: Arc<dyn Runner>,
        folders: &[&str],
        spawn: Spawn,
        now: Clock,
    ) -> Arc<MergeCards> {
        Arc::new_cyclic(|me| MergeCards {
            me: me.clone(),
            store,
            inbox,
            forge,
            runner,
            folders: folders.iter().map(|f| f.to_string()).collect(),
            spawn,
            now,
            tracked: Mutex::new(HashMap::new()),
            adopted: AtomicBool::new(false),
        })
    }

    fn now(&self) -> i64 {
        (self.now)()
    }

    pub fn targets(&self) -> Vec<Target> {
        let Ok(instances) = self.store.list_instances(None, None) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for instance in instances {
            let Ok(Some(row)) = self.store.project_repo(&instance.project) else {
                continue;
            };
            let Ok(repo) = Repo::parse(&row.repo) else {
                continue;
            };
            if !seen.insert(repo.full()) {
                continue;
            }
            out.push(Target {
                project: instance.project,
                repo,
                login: app_login(Path::new(&row.root)),
            });
        }
        out
    }

    fn pick(&self, project: Option<&str>) -> Result<Target, Refusal> {
        let mut targets = self.targets();
        match project {
            Some(name) => targets
                .into_iter()
                .find(|target| target.project == name)
                .ok_or(Refusal::NoProject),
            None => match targets.len() {
                0 => Err(Refusal::NoProject),
                1 => Ok(targets.remove(0)),
                _ => Err(Refusal::WhichProject),
            },
        }
    }

    fn adopt(&self) {
        if self.adopted.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut tracked = lock(&self.tracked);
        for item in self.inbox.items() {
            if item.state != State::Open || !item.id.starts_with(ID_PREFIX) {
                continue;
            }
            let Some(pr) = item.open.as_ref().and_then(|open| open.get("pr")) else {
                continue;
            };
            let (Some(repo), Some(number), Some(head)) = (
                pr.get("repo").and_then(Value::as_str),
                pr.get("number").and_then(Value::as_u64),
                pr.get("head").and_then(Value::as_str),
            ) else {
                continue;
            };
            tracked.insert(
                (repo.to_string(), number),
                Tracked {
                    id: item.id.clone(),
                    head: head.to_string(),
                    phase: Phase::Open,
                    created: item.created_ms,
                    item: Item::default(),
                },
            );
        }
    }

    pub fn refresh(&self) {
        self.adopt();
        for target in self.targets() {
            self.refresh_repo(&target);
        }
    }

    fn refresh_repo(&self, target: &Target) {
        let Ok(pulls) = self.forge.pulls(&target.repo) else {
            return;
        };
        let eligible: Vec<&Pull> = pulls
            .iter()
            .filter(|p| !p.is_draft && opened_by_app(&p.author, target.login.as_deref()))
            .collect();
        for pull in eligible.iter().take(SHOWN_MAX) {
            let _ = self.show(&target.repo, pull, false);
        }
        let open: HashSet<u64> = eligible.iter().map(|p| p.number).collect();
        self.close_gone(&target.repo.full(), &open);
    }

    fn close_gone(&self, repo: &str, open: &HashSet<u64>) {
        let gone: Vec<Tracked> = {
            let mut tracked = lock(&self.tracked);
            let keys: Vec<Key> = tracked
                .keys()
                .filter(|(name, number)| name == repo && !open.contains(number))
                .cloned()
                .collect();
            keys.iter().filter_map(|key| tracked.remove(key)).collect()
        };
        for entry in gone.iter().filter(|entry| entry.phase == Phase::Open) {
            self.inbox.remove(&entry.id);
        }
    }

    fn card(&self, repo: &Repo, pull: &Pull) -> Result<Card, Error> {
        let files = self.forge.files(repo, pull.number)?;
        let summary = self.forge.checks(repo, &pull.head_sha)?;
        Ok(Card {
            repo: repo.full(),
            number: pull.number,
            title: shown(pull.title.expose(), TITLE_CHARS),
            head: pull.head_sha.clone(),
            files,
            checks: Checks::of(&summary),
            failing: summary.failing.clone(),
        })
    }

    fn show(&self, repo: &Repo, pull: &Pull, again: bool) -> Result<Shown, Error> {
        let card = self.card(repo, pull)?;
        let key: Key = (repo.full(), pull.number);
        let now = self.now();
        let fresh = || format!("{ID_PREFIX}{}#{}:{now}", key.0, key.1);
        let (id, created, raise) = {
            let mut tracked = lock(&self.tracked);
            let (id, created, raise) = match tracked.get(&key) {
                Some(t) if t.phase == Phase::Open => (t.id.clone(), t.created, true),
                Some(t) if t.phase == Phase::Failed && (again || t.head != card.head) => {
                    (fresh(), now, true)
                }
                Some(t) => (t.id.clone(), t.created, false),
                None => (fresh(), now, true),
            };
            let item = card.item(&id, created);
            let same = tracked
                .get(&key)
                .is_some_and(|t| t.phase == Phase::Open && t.id == id && t.item == item);
            if raise && !same {
                tracked.insert(
                    key,
                    Tracked {
                        id: id.clone(),
                        head: card.head.clone(),
                        phase: Phase::Open,
                        created,
                        item,
                    },
                );
                (id, created, true)
            } else {
                (id, created, false)
            }
        };
        if raise {
            self.inbox.raise(
                card.item(&id, created),
                Some(Arc::new(MergeResponder {
                    cards: self.me.clone(),
                })),
            );
        }
        Ok(Shown { id, card })
    }

    pub fn ready(&self, project: Option<&str>, number: u64) -> Result<Ready, Refusal> {
        let target = self.pick(project)?;
        let pulls = self
            .forge
            .pulls(&target.repo)
            .map_err(|_| Refusal::Github)?;
        let pull = pulls
            .iter()
            .find(|p| p.number == number)
            .ok_or(Refusal::NoPull)?;
        if !opened_by_app(&pull.author, target.login.as_deref()) {
            return Err(Refusal::NotApp);
        }
        if pull.is_draft {
            return Err(Refusal::Draft);
        }
        let shown = self
            .show(&target.repo, pull, true)
            .map_err(|_| Refusal::Github)?;
        if shown.card.checks == Checks::Failing {
            return Err(Refusal::Failing(shown.card.failing));
        }
        Ok(Ready {
            id: shown.id,
            number,
            checks: shown.card.checks,
            project: target.project,
        })
    }

    fn start(&self, id: &str) -> bool {
        let work = {
            let mut tracked = lock(&self.tracked);
            let found = tracked.iter_mut().find(|(_, t)| {
                t.id == id
                    && t.phase == Phase::Open
                    && t.item.actions.iter().any(|a| a.id == ActionId::Done)
            });
            let Some((key, entry)) = found else {
                return false;
            };
            entry.phase = Phase::Working;
            (key.clone(), entry.head.clone())
        };
        let me = self.me.clone();
        let id = id.to_string();
        (self.spawn)(Box::new(move || {
            if let Some(cards) = me.upgrade() {
                cards.merge(&work.0, &id, &work.1);
            }
        }));
        true
    }

    fn merge(&self, key: &Key, id: &str, head: &str) {
        self.inbox
            .set_outcome(id, outcome(OutcomeState::Applying, None, self.now()));
        let result = self.approve_and_merge(&key.0, key.1, head);
        let (phase, done) = match &result {
            Ok(()) => (
                Phase::Queued,
                outcome(OutcomeState::Applied, None, self.now()),
            ),
            Err(why) => (
                Phase::Failed,
                outcome(OutcomeState::Failed, Some(why), self.now()),
            ),
        };
        if let Some(entry) = lock(&self.tracked).get_mut(key) {
            if entry.id == id {
                entry.phase = phase;
            }
        }
        self.inbox.set_outcome(id, done);
    }

    fn gh(&self, args: &[&str]) -> CommandResult {
        let folders: Vec<&str> = self.folders.iter().map(String::as_str).collect();
        let mut argv = vec![tool_path_in("gh", &folders)];
        argv.extend(args.iter().map(|a| a.to_string()));
        let mut call = Call::new(argv, GH_TIMEOUT);
        call.env = vec![
            ("GH_PROMPT_DISABLED".into(), "1".into()),
            ("GH_NO_UPDATE_NOTIFIER".into(), "1".into()),
            ("NO_COLOR".into(), "1".into()),
        ];
        self.runner.run(&call)
    }

    fn approve_and_merge(&self, repo: &str, number: u64, head: &str) -> Result<(), String> {
        let n = number.to_string();
        let approved = self.gh(&["pr", "review", &n, "--approve", "--repo", repo]);
        if approved.code != 0 {
            return Err(why(&approved));
        }
        let queued = self.gh(&[
            "pr",
            "merge",
            &n,
            "--squash",
            "--delete-branch",
            "--auto",
            "--repo",
            repo,
        ]);
        if queued.code == 0 {
            return Ok(());
        }
        let said = queued.err.to_ascii_lowercase();
        if !AUTO_OFF.iter().any(|text| said.contains(text)) {
            return Err(why(&queued));
        }
        let green = Repo::parse(repo)
            .ok()
            .and_then(|repo| self.forge.checks(&repo, head).ok())
            .is_some_and(|summary| summary.all_green());
        if !green {
            return Err(why(&queued));
        }
        let plain = self.gh(&[
            "pr",
            "merge",
            &n,
            "--squash",
            "--delete-branch",
            "--repo",
            repo,
        ]);
        if plain.code == 0 {
            Ok(())
        } else {
            Err(why(&plain))
        }
    }
}

fn why(result: &CommandResult) -> String {
    match result.code {
        NOT_FOUND => "gh not found".to_string(),
        TIMED_OUT => "gh timed out".to_string(),
        _ => result
            .err
            .lines()
            .chain(result.out.lines())
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(|line| shown(line, WHY_CHARS))
            .unwrap_or_else(|| "gh failed".to_string()),
    }
}

impl Sweep for MergeCards {
    fn sweep(&self, _now_ms: i64) {
        self.refresh();
    }

    fn every_ms(&self) -> i64 {
        EVERY_MS
    }
}

#[cfg(test)]
#[path = "bots_merge_tests.rs"]
pub(crate) mod tests;
