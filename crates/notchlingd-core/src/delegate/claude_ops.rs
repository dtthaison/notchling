use crate::delegate_agent_view::Names;
use crate::delegate_claude_late as claude_late;
use crate::delegate_claude_pids::RealPids;
use crate::delegate_pool_ops::{account as pool_account, Row};
use crate::delegate_quota_ops::AccountReport;
use notchling_engine::delegate::claude_account::{self, Account, Refusal, Request};
use notchling_engine::delegate::claude_jobs::{self, Holder, Job, Pids, Proc, Scan};
use notchling_engine::delegate::claude_log;
use notchling_engine::delegate::claude_run::asked_to_sign_in;
use notchling_engine::delegate::options::{Tool, DEFAULT_TIMEOUT_SECS, MAX_CLAUDE_TIMEOUT_SECS};
use notchling_engine::delegate::pool::{Asker, Caps, PoolAccount};
use notchling_engine::delegate::quota;
use notchling_engine::delegate::quota_switch::{Progress, Report};
use notchling_engine::delegate::role_models::{self, Asked, Claim, NEW_CHOICE};
use notchling_engine::delegate::switches;
use notchling_engine::limits::delegate_quota::DelegateQuota;
use notchling_engine::limits::logic::Candidate;
use notchling_engine::limits::renew::RenewState;
use notchling_engine::limits::report::UsageReport;
use notchling_engine::limits::sources::ClaudeSource;
use notchling_events::field::Count;
use notchling_events::kinds::accounts::{LaneAction, LaneChanged};
use notchling_events::spec::Outcome;
use notchling_events::{Event, Lane, Ref};
use notchling_local_api::ApiError;
use notchling_locale::delegate as words;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const SETTINGS_FILE: &str = "settings.json";
pub(crate) const CATALOG_FILE: &str = "catalog.json";

pub(crate) struct ClaudeDelegate {
    data_dir: Option<PathBuf>,
    source: Mutex<Option<Arc<dyn ClaudeSource>>>,
    flow: Mutex<()>,
    pids: Arc<dyn Pids>,
    backoff: Mutex<HashMap<String, (f64, f64)>>,
    kept: Mutex<HashMap<String, f64>>,
    quota: Arc<DelegateQuota>,
}

impl Default for ClaudeDelegate {
    fn default() -> ClaudeDelegate {
        ClaudeDelegate {
            data_dir: None,
            source: Mutex::new(None),
            flow: Mutex::new(()),
            pids: Arc::new(RealPids),
            backoff: Mutex::new(HashMap::new()),
            kept: Mutex::new(HashMap::new()),
            quota: Arc::new(DelegateQuota::default()),
        }
    }
}

pub(crate) const FIRST_RETRY_SECS: f64 = 60.0;
pub(crate) const LAST_RETRY_SECS: f64 = 6.0 * 3600.0;
pub(crate) const KEPT_EVERY_SECS: f64 = 3600.0;

fn reading(source: &dyn ClaudeSource, id: &str, now: f64) -> Option<UsageReport> {
    let usage = source.usage(id)?.as_of(now);
    Some(UsageReport::from_account(&usage))
}

pub(crate) fn accounts_of(source: &dyn ClaudeSource, now: f64) -> Vec<Account> {
    source
        .accounts()
        .into_iter()
        .map(|info| {
            let report = reading(source, &info.id, now);
            let candidate =
                Candidate::from_report(&info.id, report.as_ref(), None, info.needs_login);
            let used = match (candidate.session, candidate.week) {
                (Some(session), Some(week)) => Some(session.max(week)),
                (session, week) => session.or(week),
            };
            Account {
                id: info.id,
                email: info.email,
                used,
                needs_login: info.needs_login,
            }
        })
        .collect()
}

pub(crate) fn caller_account(
    source: &dyn ClaudeSource,
    config_dir: Option<&str>,
) -> Option<String> {
    let dir = config_dir.map(str::trim).filter(|d| !d.is_empty());
    let lane = dir.and_then(|dir| {
        let wanted = dir.trim_end_matches('/');
        source
            .lanes()
            .into_iter()
            .find(|l| l.path.trim_end_matches('/') == wanted)
    });
    match lane {
        Some(lane) => Some(lane.account_id),
        None => source.active_id(),
    }
}

pub struct Picked {
    pub account: Account,
    pub reason: String,
    pub dir: Option<String>,
    pub lane: Option<String>,
    pub opened: bool,
    pub temporary: bool,
}

pub enum Choice {
    On(Picked),
    Refused(Refusal),
}

#[cfg(any(test, feature = "testkit"))]
pub fn choose(
    source: &dyn ClaudeSource,
    enabled: &[String],
    request: &Request,
    config_dir: Option<&str>,
    out: &[(String, Option<f64>)],
) -> Result<Choice, String> {
    let wanted = Wanted {
        config_dir,
        model: "",
        caps: Caps::OWN,
        claim: None,
    };
    choose_in(source, enabled, request, wanted, out, &[], now_of_clock())
}

#[derive(Clone, Copy)]
pub(crate) struct Wanted<'a> {
    pub config_dir: Option<&'a str>,
    pub model: &'a str,
    pub caps: Caps,
    pub claim: Option<&'a Claim<'a>>,
}

pub(crate) fn choose_in(
    source: &dyn ClaudeSource,
    enabled: &[String],
    request: &Request,
    wanted: Wanted<'_>,
    out: &[(String, Option<f64>)],
    pool: &[PoolAccount],
    now: f64,
) -> Result<Choice, String> {
    let accounts = accounts_of(source, now);
    let caller = caller_account(source, wanted.config_dir);
    let asker = Asker {
        caller: caller.as_deref(),
        model: wanted.model,
        caps: wanted.caps,
    };
    let known = (accounts.as_slice(), enabled, out, pool);
    let by_rule = wanted.claim.map(|claim| {
        move |seats: &[PoolAccount], asker: Asker<'_>| claim.rank(Tool::Claude, seats, asker, now)
    });
    let ranker = by_rule
        .as_ref()
        .map(|rank| rank as claude_account::Ranker<'_>);
    let (account, reason) = match claude_account::pick_by(request, known, asker, ranker, now) {
        Ok(picked) => picked,
        Err(refusal) => return Ok(Choice::Refused(refusal)),
    };
    let lane = source
        .lanes()
        .into_iter()
        .find(|l| l.account_id == account.id);
    let picked = match lane {
        Some(lane) => Picked {
            account,
            reason,
            dir: Some(lane.path),
            lane: Some(lane.name),
            opened: false,
            temporary: lane.temporary,
        },
        None if source.active_id().as_deref() == Some(account.id.as_str()) => Picked {
            account,
            reason,
            dir: None,
            lane: None,
            opened: false,
            temporary: false,
        },
        None => {
            let lane = source.open_temporary_lane(&account.id).inspect_err(|_| {
                if source.acting() {
                    source.sign_in_failed(&account.id);
                }
            })?;
            Picked {
                account,
                reason,
                dir: Some(lane.path),
                lane: Some(lane.name),
                opened: true,
                temporary: lane.temporary,
            }
        }
    };
    Ok(Choice::On(picked))
}

fn refused(code: &str, message: &str, ask: &str, command: Option<String>) -> Value {
    let mut refused = json!({"code": code, "message": message, "ask": ask});
    if let Some(command) = command {
        refused["command"] = json!(command);
    }
    json!({"refused": refused})
}

fn now_of_clock() -> f64 {
    notchling_engine::transcript::util::now_secs()
}

const ENDED: u64 = 0;
const MAX_TOKENS: u64 = 1_000_000_000;
const MAX_COST_USD: f64 = 100_000.0;
const MAX_TEXT: usize = 200;

fn short(text: Option<String>) -> Option<String> {
    text.map(|t| t.chars().take(MAX_TEXT).collect())
}

impl ClaudeDelegate {
    pub fn open(data_dir: PathBuf) -> ClaudeDelegate {
        ClaudeDelegate {
            quota: Arc::new(DelegateQuota::open(&data_dir, Tool::Claude)),
            data_dir: Some(data_dir),
            ..ClaudeDelegate::default()
        }
    }

    pub fn quota(&self) -> Arc<DelegateQuota> {
        self.quota.clone()
    }

    fn out_accounts(&self, source: &dyn ClaudeSource, now: f64) -> Vec<(String, Option<f64>)> {
        let mut out: Vec<(String, Option<f64>)> = Vec::new();
        for entry in self.quota.hits(now) {
            if !entry.quota.applies(Tool::Claude, "", now) {
                continue;
            }
            let cleared = source.usage(&entry.account).is_some_and(|usage| {
                usage.fetched > entry.at
                    && usage.session.is_some_and(|w| w.percent < 100.0)
                    && usage.week.is_some_and(|w| w.percent < 100.0)
            });
            if cleared {
                self.quota.forget(entry.id);
                continue;
            }
            out.push((entry.account, entry.quota.out.resets_at));
        }
        out
    }

    pub fn job_pool(&self, now: f64) -> Vec<PoolAccount> {
        let settings = self.data_dir.as_ref().map(|d| d.join(SETTINGS_FILE));
        if switches::is_off(settings.as_deref(), Tool::Claude) {
            return Vec::new();
        }
        self.pool(now)
    }

    pub fn pool(&self, now: f64) -> Vec<PoolAccount> {
        let Some(source) = self.source() else {
            return Vec::new();
        };
        let _flow = self.flow();
        self.out_accounts(source.as_ref(), now);
        self.pool_of(source.as_ref(), now)
    }

    pub fn pool_asked_from(&self, config_dir: Option<&str>, now: f64) -> Vec<PoolAccount> {
        let mut rows = self.pool(now);
        if let Some(source) = self.source() {
            let asking = caller_account(source.as_ref(), config_dir);
            for row in &mut rows {
                row.asking = asking.as_deref() == Some(row.id.as_str());
            }
        }
        rows
    }

    fn live_jobs(&self) -> HashMap<String, u32> {
        let mut counts = HashMap::new();
        let Some(file) = self.jobs_file() else {
            return counts;
        };
        let scan = Scan::new(self.pids.as_ref());
        for job in claude_jobs::load(&file) {
            if !job.finished && job.live_in(&scan) {
                *counts.entry(job.account).or_insert(0) += 1;
            }
        }
        counts
    }

    pub(crate) fn turned_on(&self) -> Vec<String> {
        let settings = self.data_dir.as_ref().map(|d| d.join(SETTINGS_FILE));
        claude_account::enabled(settings.as_deref())
    }

    pub(crate) fn reports(&self) -> Vec<AccountReport> {
        let Some(source) = self.source() else {
            return Vec::new();
        };
        let enabled = self.turned_on();
        let active = source.active_id();
        source
            .accounts()
            .into_iter()
            .map(|info| {
                let on = enabled.contains(&info.id);
                AccountReport {
                    active: active.as_deref() == Some(info.id.as_str()),
                    off: !on,
                    reachable: on,
                    signed_out: info.needs_login,
                    report: source
                        .usage(&info.id)
                        .map(|usage| UsageReport::from_account(&usage)),
                    id: info.id,
                    email: info.email,
                }
            })
            .collect()
    }

    fn pool_of(&self, source: &dyn ClaudeSource, now: f64) -> Vec<PoolAccount> {
        let enabled = self.turned_on();
        let jobs = self.live_jobs();
        let hits = self.quota.hits(now);
        let active = source.active_id();
        claude_account::in_settings_order(source.accounts(), &enabled, |info| &info.id)
            .into_iter()
            .map(|info| {
                let report = reading(source, &info.id, now);
                let mine = hits
                    .iter()
                    .filter(|entry| entry.account == info.id)
                    .map(|entry| entry.quota.clone())
                    .collect();
                let unread = report.is_none();
                let login_failed = source.renewal(&info.id) == Some(RenewState::Failed);
                let account = pool_account(Row {
                    jobs: jobs.get(&info.id).copied().unwrap_or(0),
                    gemini_jobs: 0,
                    reachable: enabled.contains(&info.id),
                    active: active.as_deref() == Some(info.id.as_str()),
                    signed_out: info.needs_login,
                    report: report.as_ref(),
                    hits: mine,
                    label: &info.email,
                    id: info.id,
                });
                PoolAccount {
                    unread,
                    login_failed,
                    ..account
                }
            })
            .collect()
    }

    #[cfg(test)]
    pub fn with_pids(mut self, pids: Arc<dyn Pids>) -> ClaudeDelegate {
        self.pids = pids;
        self
    }

    pub fn set_source(&self, source: Arc<dyn ClaudeSource>) {
        *self.source.lock().unwrap_or_else(|e| e.into_inner()) = Some(source);
        self.sweep(now_of_clock());
    }

    fn source(&self) -> Option<Arc<dyn ClaudeSource>> {
        self.source
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn jobs_file(&self) -> Option<PathBuf> {
        self.data_dir.as_deref().map(claude_jobs::path)
    }

    fn flow(&self) -> std::sync::MutexGuard<'_, ()> {
        self.flow.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn backoff(&self) -> std::sync::MutexGuard<'_, HashMap<String, (f64, f64)>> {
        self.backoff.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn sweep(&self, now: f64) {
        let (Some(source), Some(file)) = (self.source(), self.jobs_file()) else {
            return;
        };
        let _flow = match self.flow.try_lock() {
            Ok(flow) => flow,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return,
        };
        self.sweep_locked(source.as_ref(), &file, now);
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, HashMap<String, f64>> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn note_kept(&self, source: &dyn ClaudeSource, lane: &str, holder: Holder, now: f64) {
        {
            let mut kept = self.kept();
            if kept.get(lane).is_some_and(|at| now < at + KEPT_EVERY_SECS) {
                return;
            }
            kept.insert(lane.to_string(), now);
        }
        source.events().push(Event::new(
            &LaneChanged {
                lane: Ref::<Lane>::new(lane),
                action: LaneAction::Kept,
                account: None,
                holder: holder.pid().map(|pid| Count(u64::from(pid))),
            },
            Outcome::Info,
            (now * 1000.0) as i64,
        ));
    }

    fn adopt_old_lanes(&self, source: &dyn ClaudeSource, file: &Path, jobs: &mut [Job]) {
        for job in jobs.iter_mut().filter(|j| j.format < claude_jobs::FORMAT) {
            if let Some(lane) = job.legacy_owner() {
                let made_by_job = source
                    .lanes()
                    .iter()
                    .find(|l| l.name == lane)
                    .is_some_and(|l| claude_jobs::lane_predates(&l.path, job.started));
                if made_by_job && source.mark_temporary_lane(lane, &job.account).is_err() {
                    continue;
                }
            }
            job.format = claude_jobs::FORMAT;
            let _ = claude_jobs::change(file, &job.id, |j| j.format = claude_jobs::FORMAT);
        }
    }

    fn close_unknown(&self, file: &Path, now: f64) {
        let Some(dir) = &self.data_dir else {
            return;
        };
        let scan = Scan::new(self.pids.as_ref());
        let ended: Vec<Job> = claude_jobs::load(file)
            .into_iter()
            .filter(|job| !job.finished && job.ended_in(now, &scan))
            .collect();
        if ended.is_empty() {
            return;
        }
        let late = claude_late::jobs(dir);
        for job in ended.into_iter().filter(|job| !late.contains(&job.id)) {
            let closed = claude_jobs::change(file, &job.id, |j| j.finished = true);
            if !matches!(closed, Ok(Some(_))) {
                continue;
            }
            let entry = claude_log::Entry {
                at: job.started,
                account: job.account,
                email: job.email,
                model: None,
                session: None,
                tokens: None,
                cost_usd: None,
                ok: false,
                unknown: true,
            };
            let _ = claude_log::append(&claude_log::path(dir), &entry);
        }
    }

    fn sweep_locked(&self, source: &dyn ClaudeSource, file: &Path, now: f64) {
        self.close_unknown(file, now);
        if !source.acting() {
            return;
        }
        for (owed, account) in self.data_dir.iter().flat_map(|d| claude_late::to_sync(d)) {
            let _ = source.sync_lane_login(&account);
            let _ = std::fs::remove_file(owed);
        }
        let mut jobs = claude_jobs::load(file);
        self.adopt_old_lanes(source, file, &mut jobs);
        let lanes = source.lanes();
        self.backoff()
            .retain(|name, _| lanes.iter().any(|l| &l.name == name));
        self.kept()
            .retain(|name, _| lanes.iter().any(|l| &l.name == name));
        let temporary: Vec<String> = lanes
            .iter()
            .filter(|l| l.temporary)
            .map(|l| l.name.clone())
            .collect();
        if jobs.is_empty() && temporary.is_empty() {
            return;
        }
        let scan = Scan::new(self.pids.as_ref());
        let mut plan = claude_jobs::plan_in(&jobs, &temporary, now, &scan);
        let late = self.data_dir.as_deref().map(claude_late::jobs);
        let unread = |id: &String| {
            late.as_ref().is_some_and(|late| late.contains(id))
                && jobs.iter().any(|job| &job.id == id && !job.finished)
        };
        plan.close.retain(|(_, ids)| !ids.iter().any(unread));
        plan.drop.retain(|id| !unread(id));
        if scan.cut() {
            for lane in &temporary {
                self.note_kept(source, lane, Holder::Unknown, now);
            }
        }
        for (lane, ids) in &plan.close {
            if self
                .backoff()
                .get(lane)
                .is_some_and(|(next, _)| now < *next)
            {
                continue;
            }
            let holder = lanes
                .iter()
                .find(|l| &l.name == lane)
                .and_then(|l| claude_jobs::lane_holder(&scan, &l.path));
            if let Some(holder) = holder {
                self.note_kept(source, lane, holder, now);
                continue;
            }
            match source.close_temporary_lane(lane) {
                Ok(_) => {
                    self.backoff().remove(lane);
                    let _ = claude_jobs::remove(file, ids);
                }
                Err(why) => {
                    let moving = why == notchling_locale::accounts::sessions_moving();
                    let waited = self.backoff().get(lane).map_or(0.0, |(_, wait)| *wait);
                    let wait = match moving {
                        true => waited,
                        false => (waited * 2.0).clamp(FIRST_RETRY_SECS, LAST_RETRY_SECS),
                    };
                    let next = now + wait.max(FIRST_RETRY_SECS);
                    self.backoff().insert(lane.clone(), (next, wait));
                    if moving {
                        continue;
                    }
                    source.events().push(Event::new(
                        &LaneChanged {
                            lane: Ref::<Lane>::new(lane),
                            action: LaneAction::Removed,
                            account: None,
                            holder: None,
                        },
                        Outcome::Failed,
                        (now * 1000.0) as i64,
                    ));
                }
            }
        }
        let _ = claude_jobs::remove(file, &plan.drop);
    }

    pub(crate) fn named(&self, names: &Names<'_>, name: &str) -> Option<String> {
        let accounts = accounts_of(self.source()?.as_ref(), now_of_clock());
        let found = names.find(name, &accounts, &self.turned_on())?;
        (names.public)(&found.id)
    }

    #[cfg(test)]
    pub fn account(&self, args: &Value, caller: Option<u32>, now: f64) -> Result<Value, ApiError> {
        let names = Names {
            agent: false,
            public: &|_| None,
        };
        self.account_as(&names, args, caller, now)
    }

    #[cfg(test)]
    pub(crate) fn account_as(
        &self,
        names: &Names<'_>,
        args: &Value,
        caller: Option<u32>,
        now: f64,
    ) -> Result<Value, ApiError> {
        self.account_beside(names, args, caller, now, &Vec::new)
    }

    pub(crate) fn account_beside(
        &self,
        names: &Names<'_>,
        args: &Value,
        caller: Option<u32>,
        now: f64,
        others: &dyn Fn() -> Vec<(Tool, Vec<PoolAccount>)>,
    ) -> Result<Value, ApiError> {
        let Some(source) = self.source() else {
            return Err(ApiError::internal(
                "Accounts are off, so no Claude account can be picked.",
            ));
        };
        let settings = self.data_dir.as_ref().map(|d| d.join(SETTINGS_FILE));
        if switches::is_off(settings.as_deref(), Tool::Claude) {
            return Ok(refused(
                "switch_off",
                &switches::refusal(Tool::Claude),
                &switches::turn_on_hint(Tool::Claude),
                Some(switches::turn_on_command(Tool::Claude)),
            ));
        }
        let request = Request::parse(args.get("account").and_then(Value::as_str));
        let says = |key: &str| args.get(key).and_then(Value::as_bool) == Some(true);
        let for_bot = says("bot");
        let catalog_file = self.data_dir.as_ref().map(|d| d.join(CATALOG_FILE));
        let by_rule = args.get("choice").and_then(Value::as_str) == Some(NEW_CHOICE)
            || role_models::new_choice_is_on();
        let claim = catalog_file
            .as_deref()
            .filter(|_| by_rule)
            .map(|file| claim_of(args, file, others()));
        let wanted = Wanted {
            config_dir: args.get("config_dir").and_then(Value::as_str),
            model: args
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            caps: if for_bot { Caps::BOTS } else { Caps::OWN },
            claim: claim.as_ref(),
        };
        let timeout = args
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_TIMEOUT_SECS)
            .clamp(1, MAX_CLAUDE_TIMEOUT_SECS);
        let enabled = claude_account::enabled(settings.as_deref());
        let Some(file) = self.jobs_file() else {
            return Err(ApiError::internal(
                "Notchling has no data folder to record the delegated job in.",
            ));
        };
        let Some(id) = claude_jobs::new_id() else {
            return Err(ApiError::internal(
                "Couldn't make an id for the delegated job.",
            ));
        };
        let _flow = self.flow();
        self.sweep_locked(source.as_ref(), &file, now);
        let out = self.out_accounts(source.as_ref(), now);
        let mut pool = self.pool_of(source.as_ref(), now);
        for row in &mut pool {
            row.label = names.name(&row.id, &row.label);
        }
        let known = accounts_of(source.as_ref(), now);
        let choice = match names.request(request, &known, &enabled) {
            Ok(request) => choose_in(
                source.as_ref(),
                &enabled,
                &request,
                wanted,
                &out,
                &pool,
                now,
            ),
            Err(refusal) => Ok(Choice::Refused(refusal)),
        };
        let picked = match choice {
            Ok(Choice::On(picked)) => picked,
            Ok(Choice::Refused(refusal)) => {
                let refusal = names.refusal(refusal);
                let (message, mut ask) = match by_rule {
                    true => (refusal.message_by_choice(), refusal.ask_by_choice()),
                    false => (refusal.message(), refusal.ask()),
                };
                let asks_again = matches!(
                    refusal,
                    Refusal::AllOut { .. } | Refusal::Busy { .. } | Refusal::NoRoomForBots(_)
                );
                let since = claim.as_ref().filter(|_| asks_again);
                let since = since.and_then(|claim| claim.since(now));
                let since = since.map(|since| since as i64);
                if let Some(since) = since {
                    let told = words::choice_claim_waiting_since(&since.to_string());
                    ask = format!("{ask} {told}");
                }
                let mut reply = refused(refusal.code(), &message, &ask, None);
                if let Refusal::AllOut {
                    earliest: Some(at), ..
                } = refusal
                {
                    reply["refused"]["resetsAt"] = json!(at);
                }
                if let Some(since) = since {
                    reply["refused"]["waitingSince"] = json!(since);
                }
                return Ok(reply);
            }
            Err(message) => return Err(ApiError::internal(names.text(message, &known))),
        };
        let Picked {
            account,
            dir,
            lane,
            opened,
            temporary,
            reason,
        } = picked;
        let job = Job {
            id,
            account: account.id.clone(),
            email: account.email.clone(),
            lane,
            started: now,
            deadline: now + timeout as f64,
            cli: caller.map(|pid| Proc::of(self.pids.as_ref(), pid)),
            child: None,
            finished: false,
            opened: opened || temporary,
            format: claude_jobs::FORMAT,
        };
        if let Err(e) = claude_jobs::begin(&file, job.clone()) {
            if opened {
                self.sweep_locked(source.as_ref(), &file, now);
            }
            return Err(ApiError::internal(format!(
                "Couldn't record the delegated job: {e}"
            )));
        }
        let mut reply = json!({
            "id": names.id(&account.id),
            "email": names.name(&account.id, &account.email),
            "configDir": dir,
            "job": job.id,
            "reason": reason,
        });
        if names.agent {
            reply["masked"] = json!(true);
        }
        Ok(reply)
    }
}

pub(crate) struct Done {
    pub at: f64,
    pub notice: Option<String>,
    pub account: String,
}

pub(crate) fn claim_of<'a>(
    args: &'a Value,
    catalog_file: &'a Path,
    others: Vec<(Tool, Vec<PoolAccount>)>,
) -> Claim<'a> {
    let says = |key: &str| args.get(key).and_then(Value::as_bool) == Some(true);
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    Claim {
        catalog_file,
        asked: Asked {
            role: text("role").map(String::from),
            urgent: says("urgent"),
            waiting_since: args.get("waiting_since").and_then(Value::as_f64),
        },
        write: says("write"),
        chat: text("chat").and_then(Tool::from_name),
        others,
    }
}

fn job_of(args: &Value, op: &str) -> Result<String, ApiError> {
    args.get("job")
        .and_then(Value::as_str)
        .filter(|j| !j.is_empty())
        .map(str::to_string)
        .ok_or_else(|| ApiError::bad_request(format!("{op} takes {{\"job\": id}}")))
}

fn unknown_job() -> ApiError {
    ApiError::bad_request(
        "That delegated job isn't running: its id is unknown or it already finished.",
    )
}

fn not_yours() -> ApiError {
    ApiError::bad_request("That delegated job belongs to another process.")
}

fn read_failed(e: std::io::Error) -> ApiError {
    ApiError::internal(format!("Couldn't read the delegated jobs: {e}"))
}

impl ClaudeDelegate {
    fn running_job(&self, file: &Path, id: &str, caller: Option<u32>) -> Result<Job, ApiError> {
        let job = claude_jobs::load(file)
            .into_iter()
            .find(|j| j.id == id)
            .filter(|j| !j.finished)
            .ok_or_else(unknown_job)?;
        if !job.from_caller(caller) {
            return Err(not_yours());
        }
        Ok(job)
    }

    pub fn started(&self, args: &Value, caller: Option<u32>) -> Result<Value, ApiError> {
        let id = job_of(args, "delegate.claude_started")?;
        let pid = args
            .get("pid")
            .and_then(Value::as_u64)
            .and_then(|p| u32::try_from(p).ok())
            .filter(|p| *p > 1)
            .ok_or_else(|| ApiError::bad_request("delegate.claude_started takes a pid."))?;
        let file = self.jobs_file().ok_or_else(unknown_job)?;
        let _flow = self.flow();
        let job = self.running_job(&file, &id, caller)?;
        let child = Proc::of(self.pids.as_ref(), pid);
        let parent = self.pids.parent_of(pid);
        let ours = |parent| job.cli.is_none_or(|cli| parent == cli.pid);
        let gone = child.start.is_none() && parent.is_none_or(ours);
        let child = match gone {
            true => Proc {
                pid,
                start: Some(ENDED),
            },
            false => child,
        };
        if let Some(cli) = job.cli.filter(|_| !gone) {
            if parent != Some(cli.pid) || child.start.is_none() {
                return Err(ApiError::bad_request(
                    "That process wasn't started by the delegated job.",
                ));
            }
        }
        claude_jobs::change(&file, &id, |j| j.child = Some(child))
            .map_err(read_failed)?
            .ok_or_else(unknown_job)?;
        Ok(json!({"ok": true}))
    }

    pub fn done(&self, args: &Value, caller: Option<u32>, now: f64) -> Result<Done, ApiError> {
        let id = job_of(args, "delegate.claude_done")?;
        let file = self.jobs_file().ok_or_else(unknown_job)?;
        let _flow = self.flow();
        let job = self.running_job(&file, &id, caller)?;
        self.finish(&file, job, args, now)
    }

    pub fn late(&self, now: f64) -> Vec<Done> {
        let (Some(dir), Some(file)) = (&self.data_dir, self.jobs_file()) else {
            return Vec::new();
        };
        let mut finished = Vec::new();
        for path in claude_late::files(dir) {
            let _flow = self.flow();
            let (Ok(late), Ok(jobs)) = (claude_late::read(&path), claude_jobs::try_load(&file))
            else {
                continue;
            };
            let known = late.and_then(|late| {
                let job = jobs
                    .into_iter()
                    .find(|job| !job.finished && late.job() == Some(job.id.as_str()))?;
                Some((job, late))
            });
            if let Some((job, late)) = known {
                if job.cli.is_some_and(|cli| cli.alive(self.pids.as_ref())) {
                    continue;
                }
                let at = late.at.min(now).max(job.started.min(now));
                match self.finish(&file, job, &late.args, at) {
                    Ok(done) => finished.push(done),
                    Err(_) => continue,
                }
            }
            let _ = std::fs::remove_file(&path);
        }
        finished
    }

    fn finish(&self, file: &Path, job: Job, args: &Value, now: f64) -> Result<Done, ApiError> {
        let id = job.id.clone();
        let text = |key: &str| args.get(key).and_then(Value::as_str).map(str::to_string);
        claude_jobs::change(file, &id, |j| j.finished = true)
            .map_err(read_failed)?
            .ok_or_else(unknown_job)?;
        let entry = claude_log::Entry {
            at: now,
            email: job.email.clone(),
            account: job.account.clone(),
            model: short(text("model")),
            session: short(text("session")),
            tokens: args
                .get("tokens")
                .and_then(Value::as_u64)
                .map(|t| t.min(MAX_TOKENS)),
            cost_usd: args
                .get("cost_usd")
                .and_then(Value::as_f64)
                .filter(|c| c.is_finite())
                .map(|c| c.clamp(0.0, MAX_COST_USD)),
            ok: args.get("ok").and_then(Value::as_bool).unwrap_or(true),
            unknown: false,
        };
        let logged = self
            .data_dir
            .as_ref()
            .map(|dir| claude_log::append(&claude_log::path(dir), &entry));
        if let Some(hit) = text("error").and_then(|error| quota::detect_at(&error, now)) {
            let entry = self.quota.record(
                Tool::Claude,
                Report {
                    account: job.account.clone(),
                    model: short(text("model")),
                    hit,
                },
                now,
            );
            self.quota.finish(entry.id, Progress::Ignored);
        }
        if let Some(source) = self.source() {
            let from_stderr = args.get("stderr").and_then(Value::as_bool) == Some(true);
            if !from_stderr && text("error").is_some_and(|error| asked_to_sign_in(&error)) {
                source.sign_in_failed(&job.account);
            } else if args.get("ok").and_then(Value::as_bool).unwrap_or(true) {
                source.login_worked(&job.account);
            }
            self.sweep_locked(source.as_ref(), file, now);
            let kept = job.lane.as_ref().is_some_and(|lane| {
                source
                    .lanes()
                    .iter()
                    .any(|l| &l.name == lane && l.account_id == job.account)
            });
            if kept && source.acting() {
                let _ = source.sync_lane_login(&job.account);
            } else if let Some(dir) = self.data_dir.as_deref().filter(|_| kept) {
                claude_late::sync_later(dir, &id, &job.account);
            }
        }
        let first = logged
            .transpose()
            .map_err(|e| ApiError::internal(format!("Couldn't write the delegation log: {e}")))?
            .unwrap_or(false);
        Ok(Done {
            at: now,
            notice: first.then(|| notchling_locale::delegate::claude_notice(&entry.email)),
            account: job.account,
        })
    }
}

#[cfg(test)]
#[path = "claude_ops_tests.rs"]
mod tests;
