use crate::acting_ops::now_ms;
use crate::bots_job_limits::job_reading_of;
use crate::bots_ports::{Cards, LimitsGate, NoAccount, Notices, Reading, ToolLimits, Waiting};
use crate::bots_review_ports::{Setup, SetupNotices};
use crate::inbox_ops::InboxOps;
use crate::limits_ops::LimitsOps;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::quota::{self, Quota, Ready, Window};
use notchling_engine::delegate::target::{self, claims_account};
use notchling_engine::forge::github::CLI as FORGE_CLI;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_engine::limits::text::{clock, Zone};
use notchling_locale as t;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const CARD_PREFIX: &str = "bot-card:";
pub const LIMIT_PREFIX: &str = "bot-limit:";
pub const UNREADABLE_PREFIX: &str = "bot-unreadable:";
pub const SETUP_PREFIX: &str = "bot-setup:";
pub const REVIEW_FAILED_PREFIX: &str = "bot-review-failed:";
pub const GRANT_PREFIX: &str = "bot-grant:";
pub const BUDGET_PREFIX: &str = "bot-budget:";
pub const BUDGET_UNKNOWN_PREFIX: &str = "bot-budget-unknown:";
pub const LEVEL_PREFIX: &str = "bot-level:";
pub const WAIT_PREFIX: &str = "bot-wait:";
const WHY_MAX: usize = 120;
const DAY_MS: i64 = 86_400_000;

pub struct RealLimits {
    limits: Arc<LimitsOps>,
    quota_dir: PathBuf,
}

impl RealLimits {
    pub fn new(limits: Arc<LimitsOps>, quota_dir: PathBuf) -> RealLimits {
        RealLimits { limits, quota_dir }
    }
}

fn five_hour(label: &str) -> bool {
    let label = label.to_lowercase();
    label.starts_with("5h") || label.starts_with("5-hour")
}

fn weekly(label: &str) -> bool {
    let label = label.to_lowercase();
    label.starts_with("week")
}

fn highest(windows: &[Window], wanted: fn(&str) -> bool) -> Option<f64> {
    windows
        .iter()
        .filter(|w| wanted(&w.label))
        .map(|w| w.percent)
        .reduce(f64::max)
}

fn reset_of(windows: &[Window], wanted: fn(&str) -> bool) -> Option<f64> {
    windows
        .iter()
        .filter(|w| wanted(&w.label))
        .max_by(|a, b| a.percent.total_cmp(&b.percent))
        .and_then(|w| w.resets_at)
}

pub fn reading_of(ready: &Ready) -> Reading {
    let all: Vec<Window> = ready
        .pools
        .iter()
        .flat_map(|p| p.windows.iter().cloned())
        .collect();
    let estimated_only = !all.is_empty() && all.iter().all(|w| w.projected);
    let windows: Vec<Window> = all.into_iter().filter(|w| !w.projected).collect();
    Reading {
        usable: ready.usable && ready.reason != Some("stale") && !estimated_only,
        five_hour: highest(&windows, five_hour),
        weekly: highest(&windows, weekly),
        weekly_resets_at: reset_of(&windows, weekly),
        five_hour_resets_at: reset_of(&windows, five_hour),
    }
}

fn window_rule(label: &str) -> Option<(f64, f64)> {
    if five_hour(label) {
        Some((crate::bots_dispatch::FIVE_HOUR_UNDER, 5.0 * 3_600.0))
    } else if weekly(label) {
        Some((crate::bots_dispatch::WEEKLY_UNDER, 7.0 * 86_400.0))
    } else {
        None
    }
}

fn saved_pool_over_limit(saved: &Quota, tool: Tool, model: &str, now: f64) -> bool {
    let wanted_pool = (!model.is_empty())
        .then(|| quota::pool_name(tool, model))
        .flatten();
    saved
        .pools
        .iter()
        .filter(|pool| wanted_pool.is_none_or(|wanted| quota::pool_matches(&pool.name, wanted)))
        .flat_map(|pool| pool.windows.iter())
        .filter(|window| !window.projected)
        .any(|window| match window_rule(&window.label) {
            Some((limit, len_secs)) => {
                let valid = window
                    .resets_at
                    .map_or(saved.fetched + len_secs > now, |at| at > now);
                valid && window.percent >= limit
            }
            None => window.percent >= quota::FULL_AT && window.resets_at.is_some_and(|at| at > now),
        })
}

pub fn pool_has_hit(
    tool: Tool,
    model: &str,
    hits: &[notchling_engine::limits::delegate_quota::Entry],
    active_account: Option<&str>,
    now: f64,
) -> bool {
    let unknown_pool = model.is_empty() || quota::pool_name(tool, model).is_none();
    hits.iter()
        .filter(|entry| entry.quota.expires_at > now)
        .filter(|entry| active_account.is_none_or(|active| entry.account == active))
        .any(|entry| unknown_pool || entry.quota.applies(tool, model, now))
}

pub fn tool_limits_of(
    tool: Tool,
    model: &str,
    saved: &Quota,
    ready: &Ready,
    hits: &[notchling_engine::limits::delegate_quota::Entry],
    active_account: Option<&str>,
    now: f64,
) -> ToolLimits {
    let stale = ready.reason == Some("stale");
    let known_hit = stale && pool_has_hit(tool, model, hits, active_account, now);
    let may_run_stale = stale
        && target::of(tool).allows_stale_limits()
        && ready.usable
        && !known_hit
        && !saved_pool_over_limit(saved, tool, model, now);
    ToolLimits {
        reading: reading_of(ready),
        stale,
        may_run_stale,
        known_hit,
    }
}

impl LimitsGate for RealLimits {
    fn reading(&self, tool: &str) -> Option<Reading> {
        let now = now_ms() as f64 / 1000.0;
        let ready = match tool {
            "claude" => {
                let seen = self.limits.claude_observed()?;
                let windows = seen
                    .windows
                    .iter()
                    .map(|(label, percent, resets_at)| Window {
                        projected: false,
                        label: label.clone(),
                        percent: *percent,
                        resets_at: *resets_at,
                    })
                    .collect();
                quota::readiness_of_windows(seen.checked, true, windows, now)
            }
            other => return file_reading(&self.quota_dir, Tool::from_name(other)?, now),
        };
        Some(reading_of(&ready))
    }

    fn job_reading(&self, tool: &str) -> Result<Option<Reading>, NoAccount> {
        if !claims_account(tool) {
            return Ok(self.reading(tool));
        }
        let now = now_ms() as f64 / 1000.0;
        job_reading_of(&self.limits.claude_job_pool(), "", now).map(Some)
    }

    fn reading_for(
        &self,
        tool: &str,
        model: &str,
        delegated: bool,
    ) -> Result<Option<ToolLimits>, NoAccount> {
        if delegated && claims_account(tool) {
            let now = now_ms() as f64 / 1000.0;
            let reading = job_reading_of(&self.limits.claude_job_pool(), model, now)?;
            return Ok(Some(ToolLimits {
                reading,
                stale: false,
                may_run_stale: false,
                known_hit: false,
            }));
        }
        let now = now_ms() as f64 / 1000.0;
        if claims_account(tool) {
            let Some(seen) = self.limits.claude_observed() else {
                return Ok(None);
            };
            let windows = seen
                .windows
                .iter()
                .map(|(label, percent, resets_at)| Window {
                    projected: false,
                    label: label.clone(),
                    percent: *percent,
                    resets_at: *resets_at,
                })
                .collect();
            let ready = quota::readiness_of_windows(seen.checked, true, windows, now);
            return Ok(Some(ToolLimits {
                reading: reading_of(&ready),
                stale: ready.reason == Some("stale"),
                may_run_stale: false,
                known_hit: false,
            }));
        }
        let Some(tool) = Tool::from_name(tool) else {
            return Ok(None);
        };
        let hits = self.limits.delegate_hits(tool, now);
        let active = self.limits.delegate_active(tool);
        Ok(file_reading_for(
            &self.quota_dir,
            tool,
            model,
            &hits,
            active.as_deref(),
            now,
        ))
    }
}

pub fn file_reading(dir: &Path, tool: Tool, now: f64) -> Option<Reading> {
    let saved = quota::load(dir, tool)?;
    Some(reading_of(&quota::readiness(Some(&saved), tool, now)))
}

pub fn file_reading_for(
    dir: &Path,
    tool: Tool,
    model: &str,
    hits: &[notchling_engine::limits::delegate_quota::Entry],
    active_account: Option<&str>,
    now: f64,
) -> Option<ToolLimits> {
    let saved = quota::load(dir, tool)?;
    let ready = quota::readiness(Some(&saved), tool, now);
    Some(tool_limits_of(
        tool,
        model,
        &saved,
        &ready,
        hits,
        active_account,
        now,
    ))
}

pub struct InboxCards {
    inbox: Arc<InboxOps>,
}

impl InboxCards {
    pub fn new(inbox: Arc<InboxOps>) -> InboxCards {
        InboxCards { inbox }
    }
}

impl Cards for InboxCards {
    fn open(&self) -> usize {
        self.inbox
            .items()
            .iter()
            .filter(|i| i.id.starts_with(CARD_PREFIX) && i.state == State::Open)
            .count()
    }
}

pub struct InboxNotices {
    inbox: Arc<InboxOps>,
}

impl InboxNotices {
    pub fn new(inbox: Arc<InboxOps>) -> InboxNotices {
        InboxNotices { inbox }
    }
}

fn tool_title(tool: &str) -> String {
    match tool {
        "claude" => "Claude Code".to_string(),
        "codex" => "Codex".to_string(),
        "agy" => "Antigravity".to_string(),
        _ => t::inbox::bots_tool_other().to_string(),
    }
}

pub struct InboxSetup {
    inbox: Arc<InboxOps>,
}

impl InboxSetup {
    pub fn new(inbox: Arc<InboxOps>) -> InboxSetup {
        InboxSetup { inbox }
    }
}

pub fn setup_item(what: Setup, day: i64, created_ms: i64) -> Item {
    let (name, title, detail) = match what {
        Setup::NoGh => (
            FORGE_CLI,
            t::inbox::bots_no_gh_title(),
            t::inbox::bots_no_gh_detail(),
        ),
        Setup::NoAuth => (
            "auth",
            t::inbox::bots_no_auth_title(),
            t::inbox::bots_no_auth_detail(),
        ),
        Setup::NoPick => (
            "pick",
            t::inbox::bots_no_pick_title(),
            t::inbox::bots_no_pick_detail(),
        ),
        Setup::NoRepo => (
            "repo",
            t::inbox::bots_no_repo_title(),
            t::inbox::bots_no_repo_detail(),
        ),
    };
    Item {
        id: format!("{SETUP_PREFIX}{name}:{day}"),
        kind: Kind::Notice,
        title: title.to_string(),
        detail: detail.to_string(),
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms,
        expires_ms: Some((day + 1) * 86_400_000),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

pub fn review_failed_item(project: &str, reason: &str, count: u32, created_ms: i64) -> Item {
    let shown =
        crate::bots_recipe::told(reason).unwrap_or_else(|| "The review failed.".to_string());
    Item {
        id: format!("{REVIEW_FAILED_PREFIX}{project}"),
        kind: Kind::Notice,
        title: t::inbox::bots_review_failed_title(project),
        detail: t::inbox::bots_review_failed_detail(&count.to_string(), &shown),
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms,
        expires_ms: None,
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

impl SetupNotices for InboxSetup {
    fn missing(&self, what: Setup, day: i64) {
        self.inbox.raise(setup_item(what, day, now_ms()), None);
    }

    fn repeated_failure(&self, project: &str, reason: &str, count: u32) {
        let id = format!("{REVIEW_FAILED_PREFIX}{project}");
        if self
            .inbox
            .own_item(&id)
            .is_some_and(|item| item.state != State::Open)
        {
            self.inbox.remove(&id);
        }
        self.inbox
            .raise(review_failed_item(project, reason, count, now_ms()), None);
    }

    fn clear_failures(&self, project: &str) {
        let id = format!("{REVIEW_FAILED_PREFIX}{project}");
        if self
            .inbox
            .own_item(&id)
            .is_some_and(|item| item.state == State::Open)
        {
            self.inbox.remove(&id);
        }
    }
}

pub fn limit_item(tool: &str, day: i64, resets_at: i64, created_ms: i64) -> Item {
    Item {
        id: format!("{LIMIT_PREFIX}{tool}:{day}"),
        kind: Kind::Notice,
        title: t::inbox::bots_limit_title(&tool_title(tool)),
        detail: t::inbox::bots_limit_detail().to_string(),
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms,
        expires_ms: Some(resets_at + crate::bots_dispatch::JITTER_HIGH_MS),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

pub fn budget_item(project: &str, resets_at: u64, created_ms: i64) -> Item {
    let resets = t::inbox::budget_resets_at(&notchling_work::delivery::date::ymd(resets_at));
    Item {
        id: format!("{BUDGET_PREFIX}{project}:{resets_at}"),
        kind: Kind::Notice,
        title: t::inbox::budget_spent_title(project),
        detail: t::inbox::budget_spent_detail(&resets),
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms,
        expires_ms: Some(
            i64::try_from(resets_at)
                .unwrap_or(i64::MAX / 2000)
                .saturating_mul(1000),
        ),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

pub fn budget_unknown_item(project: &str, day: i64, created_ms: i64) -> Item {
    Item {
        id: format!("{BUDGET_UNKNOWN_PREFIX}{project}:{day}"),
        kind: Kind::Notice,
        title: notchling_locale::delivery::budget_unreadable().to_string(),
        detail: project.to_string(),
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms,
        expires_ms: Some(day.saturating_add(1).saturating_mul(DAY_MS)),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

pub fn grant_item(bot: &str, project: &str, card: &str, today: bool, created_ms: i64) -> Item {
    let stage = if today { "today" } else { "soon" };
    Item {
        id: format!("{GRANT_PREFIX}{bot}:{project}:{card}:{stage}"),
        kind: Kind::Notice,
        title: if today {
            t::inbox::bots_grant_today_title().to_string()
        } else {
            t::inbox::bots_grant_soon_title().to_string()
        },
        detail: t::inbox::bots_grant_detail(bot, project),
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms,
        expires_ms: Some(created_ms + 3 * 86_400_000),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

pub fn unreadable_item(tool: &str, day: i64, created_ms: i64) -> Item {
    Item {
        id: format!("{UNREADABLE_PREFIX}{tool}:{day}"),
        kind: Kind::Notice,
        title: t::inbox::bots_unreadable_title(&tool_title(tool)),
        detail: t::inbox::bots_unreadable_detail().to_string(),
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms,
        expires_ms: Some((day + 1) * 86_400_000),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

fn notice(id: String, title: String, detail: String, created_ms: i64) -> Item {
    Item {
        id,
        kind: Kind::Notice,
        title,
        detail,
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms,
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

pub fn level_item(bot: &str, project: &str, created_ms: i64) -> Item {
    notice(
        format!("{LEVEL_PREFIX}{project}:{bot}"),
        t::inbox::bots_level_title(project),
        t::inbox::bots_level_detail(bot),
        created_ms,
    )
}

pub fn wait_item(w: &Waiting, now: i64) -> Item {
    let time = |at: i64| clock(at as f64 / 1000.0, now as f64 / 1000.0, Zone::LOCAL);
    let why: String = w.why.chars().take(WHY_MAX).collect();
    let next = w.until.filter(|at| *at > now).map_or_else(
        || t::inbox::bots_wait_next().to_string(),
        |at| t::inbox::bots_wait_next_at(&time(at)),
    );
    let mut detail = t::inbox::bots_wait_detail(&why, &w.item, &w.project, &time(w.since), &next);
    if w.more > 0 {
        detail = format!("{detail} {}", t::inbox::bots_wait_more(w.more as i64));
    }
    Item {
        expires_ms: Some(w.told_at + DAY_MS),
        ..notice(
            format!("{WAIT_PREFIX}{}", w.key),
            t::inbox::bots_wait_title().to_string(),
            detail,
            w.told_at,
        )
    }
}

impl InboxNotices {
    fn gone(&self, prefix: &str, kept: impl Fn(&str) -> bool) -> Vec<String> {
        let ids = self.inbox.own_items().into_iter().map(|item| item.id);
        ids.filter(|id| id.strip_prefix(prefix).is_some_and(|key| !kept(key)))
            .collect()
    }
}

impl Notices for InboxNotices {
    fn unknown_levels(&self, bots: &[(String, String)]) {
        let named = |key: &str| bots.iter().any(|(b, p)| key == format!("{p}:{b}"));
        for id in self.gone(LEVEL_PREFIX, named) {
            self.inbox.remove(&id);
        }
        for (bot, project) in bots {
            let item = level_item(bot, project, now_ms());
            if self.inbox.own_item(&item.id).is_none() {
                self.inbox.raise(item, None);
            }
        }
    }

    fn waits(&self, open: &[Waiting], now: i64) {
        for id in self.gone(WAIT_PREFIX, |key| open.iter().any(|w| w.key == key)) {
            self.inbox.withdraw(&id);
        }
        for w in open {
            let item = wait_item(w, now);
            match self.inbox.own_item(&item.id) {
                Some(old) if old.created_ms != w.told_at => self.inbox.remove(&old.id),
                Some(old) if old.state != State::Open || old.detail == item.detail => continue,
                _ => {}
            }
            self.inbox.raise(item, None);
        }
    }

    fn unreadable(&self, tool: &str, day: i64) {
        self.inbox.raise(unreadable_item(tool, day, now_ms()), None);
    }

    fn grant_ending(&self, bot: &str, project: &str, card: &str, today: bool) {
        self.inbox
            .raise(grant_item(bot, project, card, today, now_ms()), None);
    }

    fn budget_spent(&self, project: &str, resets_at: u64) {
        self.inbox
            .raise(budget_item(project, resets_at, now_ms()), None);
    }

    fn budget_unknown(&self, project: &str, day: i64) {
        self.inbox
            .raise(budget_unknown_item(project, day, now_ms()), None);
    }

    fn limit_reached(&self, tool: &str, day: i64, resets_at: i64, _parked: usize) {
        self.inbox
            .raise(limit_item(tool, day, resets_at, now_ms()), None);
    }
}

#[cfg(test)]
#[path = "real_claude_tests.rs"]
mod claude_tests;

#[cfg(test)]
#[path = "real_tests.rs"]
mod tests;
