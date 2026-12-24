use super::claude::{Announce, Observed};
use super::delegate_quota::DelegateQuota;
use super::logic::{
    announcement, blocked_until, decide_switch, may_switch, pick_target, watched_bars,
    watched_windows, Candidate, Mark, SwitchDecision, IN_USE_FRESH_FOR, SWITCH_GAP,
};
use super::mode::{LimitConfig, LimitMode, WatchedProvider, ANTIGRAVITY, CODEX};
use super::report::{BarKind, UsageReport};
use super::sources::{LimitWhy, ProviderAccountInfo, ProviderSource};
use super::text::{climb, Zone};
use super::usage::UsageWindow;
use crate::delegate::options::Tool;
use notchling_events::kinds::choices::LimitWindow;
use std::collections::HashMap;
use std::sync::Arc;

fn limit_why(report: &UsageReport, group: Option<&str>, switch_at: f64) -> LimitWhy {
    watched_bars(report, group)
        .into_iter()
        .map(|(_, bar)| bar)
        .filter(|bar| bar.percent >= switch_at)
        .max_by(|a, b| a.percent.total_cmp(&b.percent))
        .map_or_else(LimitWhy::default, |bar| LimitWhy {
            window: Some(match bar.kind {
                BarKind::Session => LimitWindow::FiveHour,
                BarKind::Week => LimitWindow::Weekly,
                BarKind::Other => LimitWindow::Other,
            }),
            used_pct: Some(bar.percent),
        })
}

#[path = "provider_delegate.rs"]
mod delegate;

const BUSY_RECHECK: f64 = 60.0;
const EXTRA_SWITCHES: usize = 2;

#[derive(Clone, Debug)]
pub struct Setup {
    pub provider: WatchedProvider,
    pub primary_group: Option<String>,
    pub busy_text: String,
}

impl Setup {
    pub fn codex() -> Setup {
        Setup {
            provider: CODEX,
            primary_group: Some("Codex".into()),
            busy_text: "A Codex session is running, so Notchling won't switch now.".into(),
        }
    }

    pub fn antigravity() -> Setup {
        Setup {
            provider: ANTIGRAVITY,
            primary_group: None,
            busy_text: "Antigravity or an agy session is running, so Notchling won't switch now."
                .into(),
        }
    }
}

pub struct ProviderLimitWatcher {
    source: Arc<dyn ProviderSource>,
    setup: Setup,
    config: Arc<LimitConfig>,
    switch_at: Box<dyn Fn() -> i64 + Send + Sync>,
    can_switch_now: Box<dyn Fn() -> bool + Send + Sync>,
    announce: Announce,
    zone: Zone,
    marks: HashMap<String, Mark>,
    blocked: HashMap<String, f64>,
    last_switch: Option<f64>,
    last_note: Option<f64>,
    busy_since: Option<f64>,
    blind: Option<String>,
    observed: Observed,
    delegate: Option<delegate::WatchQuota>,
    on_estimate: Option<(String, f64)>,
    out_on_check: Option<String>,
    extra_switches: Vec<f64>,
}

impl ProviderLimitWatcher {
    pub fn new(
        source: Arc<dyn ProviderSource>,
        setup: Setup,
        config: Arc<LimitConfig>,
        switch_at: Box<dyn Fn() -> i64 + Send + Sync>,
        can_switch_now: Box<dyn Fn() -> bool + Send + Sync>,
        announce: Announce,
    ) -> ProviderLimitWatcher {
        ProviderLimitWatcher {
            source,
            setup,
            config,
            switch_at,
            can_switch_now,
            announce,
            zone: Zone::LOCAL,
            marks: HashMap::new(),
            blocked: HashMap::new(),
            last_switch: None,
            last_note: None,
            busy_since: None,
            blind: None,
            observed: Observed::default(),
            delegate: None,
            on_estimate: None,
            out_on_check: None,
            extra_switches: Vec::new(),
        }
    }

    pub fn with_zone(mut self, zone: Zone) -> ProviderLimitWatcher {
        self.zone = zone;
        self
    }

    pub fn with_delegate_quota(
        mut self,
        tool: Tool,
        quota: Arc<DelegateQuota>,
        gate_dir: Option<std::path::PathBuf>,
    ) -> Self {
        self.delegate = Some(delegate::WatchQuota {
            tool,
            quota,
            gate_dir,
        });
        self
    }

    pub fn observed(&self) -> Observed {
        Observed {
            last_switch: self.last_switch,
            ..self.observed.clone()
        }
    }

    pub fn setup(&self) -> &Setup {
        &self.setup
    }

    pub fn mode(&self) -> LimitMode {
        self.config.mode(&self.setup.provider)
    }

    fn say(&self, text: &str) {
        (self.announce)(text);
    }

    fn prefix(&self) -> String {
        format!("{}: ", self.setup.provider.label)
    }

    pub fn check(&mut self, now: f64) {
        let mode = self.mode();
        if self.check_delegate(now, mode) {
            return;
        }
        if mode == LimitMode::Off {
            self.blind = None;
            self.observed = Observed::default();
            return;
        }
        let accounts = self.source.accounts();
        let Some(active) = self
            .source
            .active_id()
            .and_then(|id| accounts.iter().find(|a| a.id == id).cloned())
        else {
            self.blind = None;
            return;
        };
        let reading = self.source.usage_report(&active.id);
        let fresh = reading
            .as_ref()
            .is_some_and(|r| now - r.fetched <= IN_USE_FRESH_FOR);
        let stale = reading.is_some() && !fresh;
        let Some(report) = reading.filter(|r| now - r.fetched <= IN_USE_FRESH_FOR) else {
            if !stale {
                self.blind = None;
            } else if self.setup.provider.id == ANTIGRAVITY.id
                && self.blind.as_deref() != Some(active.id.as_str())
            {
                self.blind = Some(active.id.clone());
                let text = format!(
                    "{}the limits of {} can't be read now, so Notchling won't switch accounts on old numbers.",
                    self.prefix(),
                    active.email
                );
                self.say(&text);
            }
            return;
        };
        self.blind = None;
        let primary_group = self.setup.primary_group.clone();
        let group = primary_group.as_deref();
        let windows = watched_windows(&report, group);
        self.observed = Observed {
            active_id: Some(active.id.clone()),
            active_email: Some(active.email.clone()),
            windows: windows
                .iter()
                .map(|(n, w)| (n.clone(), w.percent, w.resets_at))
                .collect(),
            last_switch: self.last_switch,
            checked: Some(now),
            usage: None,
        };
        let will_switch = mode == LimitMode::NotifyAndSwitch;
        let switch_at = (self.switch_at)();
        self.check_estimate(&active.id, report.fetched, &windows, switch_at);
        let skip90 = will_switch && switch_at <= 90;
        let named: Vec<(String, Option<UsageWindow>)> =
            windows.iter().map(|(n, w)| (n.clone(), Some(*w))).collect();
        let text = announcement(&mut self.marks, &active.id, &named, skip90)
            .map(|f| climb(&self.prefix(), &active.email, &f, now, self.zone));
        if !will_switch {
            if let Some(text) = text {
                self.say(&text);
            }
            return;
        }

        let candidates: Vec<Candidate> = accounts
            .iter()
            .filter(|account| {
                self.delegate.as_ref().is_none_or(|delegate| {
                    let full_pools = super::logic::watched_bars(&report, group);
                    !full_pools.iter().any(|(pool, bar)| {
                        bar.percent >= switch_at as f64
                            && pool.is_some_and(|name| {
                                delegate.quota.pool_blocked(&account.id, name, now)
                            })
                    })
                })
            })
            .map(|a| {
                Candidate::from_report(
                    &a.id,
                    self.source.usage_report(&a.id).as_ref(),
                    group,
                    a.needs_login || !a.switchable,
                )
            })
            .collect();
        self.extra_switches.retain(|at| now - at < SWITCH_GAP);
        let recheck = self.out_on_check.as_deref() == Some(active.id.as_str())
            && self.extra_switches.len() < EXTRA_SWITCHES;
        let last_switch = if recheck { None } else { self.last_switch };
        let mut busy_since = self.busy_since;
        let can_switch_now = &self.can_switch_now;
        let mut gate = None;
        let mut idle = || {
            if busy_since.is_some_and(|since| now - since < BUSY_RECHECK) {
                return false;
            }
            let ok = self.take_gate().is_ok_and(|lease| {
                gate = lease;
                can_switch_now()
            });
            busy_since = if ok { None } else { Some(now) };
            ok
        };
        let decision = decide_switch(
            &windows,
            switch_at,
            Some(&active.id),
            &candidates,
            &self.blocked,
            last_switch,
            now,
            &mut idle,
        );
        self.busy_since = busy_since;
        match decision {
            SwitchDecision::Stay => {
                if let Some(text) = text {
                    self.say(&text);
                }
            }
            SwitchDecision::Busy => {
                let why = format!(
                    "{} Switch accounts yourself when it's done.",
                    self.setup.busy_text
                );
                self.note(text, &why, now);
            }
            SwitchDecision::NoRoom => {
                let why = format!(
                    "No other {} account has room left.",
                    self.setup.provider.label
                );
                self.note(text, &why, now);
            }
            SwitchDecision::SwitchTo(mut id) => {
                let others: Vec<UsageWindow> = windows.iter().map(|(_, w)| *w).collect();
                let until = blocked_until(None, None, &others, switch_at as f64, now);
                let extra = recheck && !may_switch(self.last_switch, now);
                let mut refused = self.blocked.clone();
                let mut failure = None;
                let limit = limit_why(&report, group, switch_at as f64);
                loop {
                    let Some(to) = accounts.iter().find(|a| a.id == id) else {
                        return;
                    };
                    match self.switch(&active, to, &limit, group, now) {
                        Ok(()) => {
                            self.blocked.insert(active.id.clone(), until);
                            self.out_on_check = None;
                            if extra {
                                self.extra_switches.push(now);
                            }
                            return;
                        }
                        Err((why, busy)) => {
                            if !busy {
                                failure = Some(why);
                                break;
                            }
                            failure = failure.or(Some(why));
                        }
                    }
                    refused.insert(id, f64::INFINITY);
                    match pick_target(&candidates, Some(&active.id), now, switch_at, &refused) {
                        Some(next) => id = next.id.clone(),
                        None => break,
                    }
                }
                if let Some(why) = failure {
                    self.say(&why);
                }
            }
        }
    }

    fn check_estimate(
        &mut self,
        active: &str,
        fetched: f64,
        windows: &[(String, UsageWindow)],
        switch_at: i64,
    ) {
        if self.out_on_check.as_deref().is_some_and(|id| id != active) {
            self.out_on_check = None;
        }
        let Some((id, at)) = self.on_estimate.clone() else {
            return;
        };
        if id != active {
            self.on_estimate = None;
            return;
        }
        if fetched >= at {
            self.on_estimate = None;
            if windows.iter().any(|(_, w)| w.percent >= switch_at as f64) {
                self.out_on_check = Some(id);
            }
        }
    }

    fn switch(
        &mut self,
        from: &ProviderAccountInfo,
        to: &ProviderAccountInfo,
        why: &LimitWhy,
        group: Option<&str>,
        now: f64,
    ) -> Result<(), (String, bool)> {
        let known = self.source.usage_report(&to.id);
        let estimate = Candidate::from_report(&to.id, known.as_ref(), group, false).projected;
        if let Err(e) = self.source.switch_for_limit(&to.id, why) {
            return Err((
                format!("{}couldn't switch accounts: {}", self.prefix(), e.message),
                e.busy,
            ));
        }
        self.on_estimate = estimate.then(|| (to.id.clone(), now));
        self.last_switch = Some(now);
        let room = known
            .map(|report| {
                watched_windows(&report, group)
                    .iter()
                    .map(|(_, w)| w.percent)
                    .fold(0.0, f64::max)
            })
            .unwrap_or(0.0);
        let basis = if estimate { ", estimated" } else { "" };
        self.say(&format!(
            "{}switched from {} to {} ({}% used{basis}) because of the usage limit.",
            self.prefix(),
            from.email,
            to.email,
            room.round() as i64
        ));
        Ok(())
    }

    fn note(&mut self, text: Option<String>, reason: &str, now: f64) {
        if let Some(text) = text {
            self.last_note = Some(now);
            self.say(&format!("{text} {reason}"));
        } else if self.last_note.is_none_or(|t| now - t > SWITCH_GAP) {
            self.last_note = Some(now);
            self.say(&format!("{}{reason}", self.prefix()));
        }
    }
}
