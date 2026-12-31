use crate::acting::Control;
use crate::switches::{Switch, Switches};

use super::flows::{add_panel, taken, AddPanel};
use super::limits::{self, LimitGroup, LimitLine, LimitNote, Zone};
use super::store::Snapshot;
use super::wire::{Login, Provider, Renewal};
use notchling_engine::limits::report::UsageReport;
use notchling_locale as t;

pub const CLAUDE_CODE: &str = "claudeCode";
pub const CLAUDE_DESKTOP: &str = "claudeDesktop";
pub const CODEX: &str = "codex";
pub const ANTIGRAVITY: &str = "antigravity";

pub const AGENT: &str = "notchlingAgent";

pub const TAB_ORDER: [&str; 5] = [CLAUDE_CODE, CLAUDE_DESKTOP, CODEX, ANTIGRAVITY, AGENT];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Accounts,
    TokenCost,
    GitHub,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Accounts, Tab::TokenCost, Tab::GitHub];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Accounts => "Accounts",
            Tab::TokenCost => "Token Cost",
            Tab::GitHub => "GitHub",
        }
    }
}

pub const REFRESH_TIP: &str = "Refresh accounts, limits and cost";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderTab {
    pub id: String,
    pub title: String,
}

pub fn title_of(id: &str) -> &'static str {
    match id {
        CLAUDE_CODE => "Claude Code",
        CLAUDE_DESKTOP => "Claude Desktop",
        CODEX => "Codex",
        ANTIGRAVITY => "Antigravity",
        AGENT => t::accounts::agent_tab(),
        _ => "Accounts",
    }
}

pub fn tabs(s: &Snapshot) -> Vec<ProviderTab> {
    TAB_ORDER
        .iter()
        .filter(|id| {
            **id == CLAUDE_CODE
                || **id == AGENT
                || s.providers.providers.iter().any(|p| p.id == **id)
        })
        .map(|id| ProviderTab {
            id: (*id).to_owned(),
            title: title_of(id).to_owned(),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowAction {
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub title: &'static str,
    pub action: RowAction,
    pub control: Control,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowContent {
    None,
    Text { text: String, warning: bool },
    Limits(Vec<LimitGroup>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AccountRow {
    pub id: String,
    pub provider: String,
    pub email: String,
    pub subtitle: String,
    pub in_use: bool,
    pub switch: Option<Control>,
    pub menu: Vec<MenuItem>,
    pub content: RowContent,
    pub cost: Option<String>,
    pub paused: bool,
    pub login: Option<Control>,
    pub at_page: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub provider: String,
    pub title: &'static str,
    pub empty: Option<&'static str>,
    pub rows: Vec<AccountRow>,
    pub note: Option<String>,
    pub add: AddPanel,
    pub off: Option<&'static str>,
    pub error: Option<String>,
}

fn gate(switches: &Switches, busy: bool) -> Control {
    let control = switches.control(Switch::Accounts);
    if busy && control.enabled {
        Control {
            enabled: false,
            tooltip: None,
        }
    } else {
        control
    }
}

pub fn login_control(accounts: Control, acting: crate::acting::Acting) -> Control {
    if accounts.enabled {
        acting.control()
    } else {
        accounts
    }
}

fn cost_line(s: &Snapshot, account: &str) -> Option<String> {
    let summary = s.cost.as_ref()?.by_account.get(account)?;
    (summary.month > 0.0).then(|| {
        format!(
            "Today {} · 7 days {} · 30 days {}",
            super::cost::dollars(summary.today),
            super::cost::dollars(summary.week),
            super::cost::dollars(summary.month)
        )
    })
}

fn used_up(line: &LimitLine) -> Option<String> {
    if line.percent < 100.0 {
        return None;
    }
    let when = match line.resets.as_deref() {
        Some(text) => Some(text.strip_prefix("resets ")?),
        None => None,
    };
    match (line.label.as_str(), when) {
        ("Week", Some(when)) => Some(t::accounts::used_up_week(when)),
        ("Week", None) => Some(t::accounts::used_up_week_unknown().to_owned()),
        ("5 hours", Some(when)) => Some(t::accounts::used_up_session(when)),
        ("5 hours", None) => Some(t::accounts::used_up_session_unknown().to_owned()),
        _ => None,
    }
}

fn with_news(content: RowContent, said: Option<&Login>) -> RowContent {
    let news = said.map(|l| LimitNote {
        text: l.message.clone(),
        warning: l.state == "failed",
    });
    match content {
        RowContent::Limits(mut groups) => {
            let mut notes: Vec<LimitNote> = news.into_iter().collect();
            for label in ["Week", "5 hours"] {
                let mut lines = groups.iter().flat_map(|g| g.lines.iter());
                if let Some(text) = lines.find(|l| l.label == label).and_then(used_up) {
                    notes.push(LimitNote {
                        text,
                        warning: true,
                    });
                }
            }
            if !notes.is_empty() {
                groups.push(LimitGroup {
                    name: None,
                    lines: Vec::new(),
                    notes,
                });
            }
            RowContent::Limits(groups)
        }
        content => match news {
            Some(LimitNote { text, warning }) => RowContent::Text { text, warning },
            None => content,
        },
    }
}

fn claude_page(s: &Snapshot, switches: &Switches, busy: bool, now: f64, zone: Zone) -> Page {
    let on = switches.is_on(Switch::Accounts);
    let watched = s.limits.claude_for(s.claude.active.as_deref());
    let windows = watched
        .map(|p| limits::from_windows(&p.windows, now, zone))
        .unwrap_or_default();
    let checked = watched.and_then(|p| p.checked);
    let rows = s
        .claude
        .accounts
        .iter()
        .map(|a| {
            let in_use = s.claude.active.as_deref() == Some(a.id.as_str());
            let mut subtitle = a.plan.clone().unwrap_or_default();
            if let Some(lane) = &a.lane {
                if !subtitle.is_empty() {
                    subtitle.push_str(" · ");
                }
                subtitle.push_str(&format!("{lane} lane"));
            }
            let report = s.claude_usage.reports.get(&a.id);
            let watched_is_newer = report.is_none_or(|r| checked.is_some_and(|at| at > r.fetched));
            let pause = s.claude_usage.paused.get(&a.id);
            let others = pause.is_some_and(|p| p.other_account);
            let renewal = s
                .claude_usage
                .renewals
                .get(&a.id)
                .filter(|state| !others || **state != Renewal::Failed);
            let paused = pause
                .filter(|_| on && !a.needs_login)
                .map(|p| match renewal {
                    Some(Renewal::Failed) => t::accounts::renew_failed().to_owned(),
                    _ => super::paused::row_text(p, now, zone),
                });
            let login = s.claude.logins.get(&a.id);
            let running = login.is_some_and(Login::running);
            let at_page = login.is_some_and(Login::at_page);
            let works = !a.needs_login && paused.is_none();
            let said = login.filter(|l| l.running() || works == (l.state == "signed_in"));
            let content = if a.needs_login {
                RowContent::Text {
                    text: "Signed out. Add this account again to sign in.".into(),
                    warning: true,
                }
            } else if in_use && !windows.is_empty() && watched_is_newer {
                RowContent::Limits(vec![LimitGroup {
                    name: None,
                    lines: windows.clone(),
                    notes: Vec::new(),
                }])
            } else if let Some(report) = report {
                if report.is_empty() {
                    RowContent::Text {
                        text: "This account reports no limits.".into(),
                        warning: false,
                    }
                } else if paused.is_some() {
                    let report = super::paused::emptied(report, now);
                    RowContent::Limits(limits::groups(&report, now, zone))
                } else {
                    RowContent::Limits(limits::groups(report, now, zone))
                }
            } else if let Some(state) = renewal {
                RowContent::Text {
                    text: match state {
                        Renewal::Renewing => t::accounts::renewing().into(),
                        Renewal::Failed => t::accounts::renew_failed().into(),
                    },
                    warning: *state == Renewal::Failed,
                }
            } else if let Some(text) = &paused {
                RowContent::Text {
                    text: text.clone(),
                    warning: true,
                }
            } else if let Some(why) = s.claude_usage.errors.get(&a.id) {
                RowContent::Text {
                    text: format!("Couldn't read limits. {why}"),
                    warning: true,
                }
            } else if on {
                RowContent::Text {
                    text: "Checking limits…".into(),
                    warning: false,
                }
            } else {
                RowContent::Text {
                    text: "Limits show once Accounts is on.".into(),
                    warning: false,
                }
            };
            AccountRow {
                id: a.id.clone(),
                provider: CLAUDE_CODE.into(),
                email: a.email.clone(),
                subtitle,
                in_use,
                switch: (!in_use && !a.needs_login).then(|| gate(switches, busy)),
                menu: vec![MenuItem {
                    title: "Remove…",
                    action: RowAction::Remove,
                    control: gate(switches, busy),
                }],
                content: with_news(super::paused::with_note(content, paused.as_deref()), said),
                cost: cost_line(s, &a.id),
                paused: paused.is_some(),
                login: (paused.is_some()
                    || running
                    || (a.needs_login && (a.lane.is_some() || in_use)))
                    .then(|| gate(switches, busy || (running && !at_page))),
                at_page,
            }
        })
        .collect::<Vec<_>>();
    Page {
        provider: CLAUDE_CODE.into(),
        title: title_of(CLAUDE_CODE),
        empty: rows
            .is_empty()
            .then_some("No accounts yet. Add one to see its limits and switch to it.")
            .map(|text| unless_lost(s, text)),
        rows,
        note: None,
        add: add_panel(CLAUDE_CODE, s, switches, busy),
        off: switches.message(Switch::Accounts),
        error: s.error.clone(),
    }
}

fn default_plan(provider: &str) -> &'static str {
    match provider {
        CODEX => "ChatGPT",
        ANTIGRAVITY => "Google Account",
        _ => "",
    }
}

fn unless_lost(s: &Snapshot, text: &'static str) -> &'static str {
    match s.lost {
        true => notchling_locale::accounts::reconnecting(),
        false => text,
    }
}

fn empty_text(provider: &str) -> &'static str {
    match provider {
        CLAUDE_DESKTOP => "No accounts in Claude Desktop yet. Use Add Account to sign in to one.",
        CODEX => "Sign in to Codex and Notchling saves the account here.",
        ANTIGRAVITY => "Sign in to Antigravity and Notchling saves the account here.",
        _ => "No accounts yet.",
    }
}

fn desktop_limits<'a>(s: &'a Snapshot, uuid: &str) -> Option<&'a UsageReport> {
    s.claude
        .accounts
        .iter()
        .filter(|c| c.id.split(':').next() == Some(uuid))
        .find_map(|c| s.claude_usage.reports.get(&c.id))
}

fn provider_page(
    p: &Provider,
    s: &Snapshot,
    switches: &Switches,
    busy: bool,
    now: f64,
    zone: Zone,
) -> Page {
    let reports = s.usage.get(&p.id);
    let standing = s.standing.get(&p.id);
    let held = busy || taken(p);
    let rows = p
        .accounts
        .iter()
        .map(|a| {
            let in_use = p.active_id.as_deref() == Some(a.id.as_str());
            let report = reports.and_then(|r| r.get(&a.id)).or_else(|| {
                (p.id == CLAUDE_DESKTOP)
                    .then(|| desktop_limits(s, &a.id))
                    .flatten()
            });
            let why = s.limit_errors.get(&p.id).and_then(|m| m.get(&a.id));
            let calm = s.limit_calm.get(&p.id).is_some_and(|c| c.contains(&a.id));
            let codex_groups = (p.id == CODEX)
                .then(|| {
                    limits::codex_groups(report, standing.and_then(|m| m.get(&a.id)), now, zone)
                })
                .filter(|g| !g.is_empty());
            let content = match (codex_groups, report) {
                (Some(groups), _) => RowContent::Limits(groups),
                (None, Some(report)) if p.id == ANTIGRAVITY => {
                    RowContent::Limits(limits::antigravity_groups(report, now, zone))
                }
                (None, Some(report)) => RowContent::Limits(limits::groups(report, now, zone)),
                (None, None) => match (p.id.as_str(), in_use, why) {
                    (ANTIGRAVITY, true, _) => RowContent::Text {
                        text: "Open Antigravity or an Antigravity chat to read its limits.".into(),
                        warning: false,
                    },
                    (_, _, Some(why)) if calm => RowContent::Text {
                        text: why.clone(),
                        warning: false,
                    },
                    (_, _, Some(why)) => RowContent::Text {
                        text: t::accounts::limits_error(why),
                        warning: true,
                    },
                    (CODEX, false, None) => RowContent::Text {
                        text: "Limits show again once you switch to it.".into(),
                        warning: false,
                    },
                    _ => RowContent::None,
                },
            };
            let content = if a.needs_login {
                RowContent::Text {
                    text: "Signed out. Add this account again to sign in.".into(),
                    warning: true,
                }
            } else {
                content
            };
            AccountRow {
                id: a.id.clone(),
                provider: p.id.clone(),
                email: a.email.clone(),
                subtitle: a
                    .plan
                    .clone()
                    .unwrap_or_else(|| default_plan(&p.id).to_owned()),
                in_use,
                switch: (!in_use && a.switchable && !a.needs_login).then(|| gate(switches, held)),
                menu: vec![MenuItem {
                    title: if p.id == CLAUDE_DESKTOP {
                        "Remove from List…"
                    } else {
                        "Remove…"
                    },
                    action: RowAction::Remove,
                    control: gate(switches, held),
                }],
                content,
                cost: cost_line(s, &a.id),
                paused: false,
                login: None,
                at_page: false,
            }
        })
        .collect::<Vec<_>>();
    Page {
        provider: p.id.clone(),
        title: title_of(&p.id),
        empty: rows.is_empty().then(|| unless_lost(s, empty_text(&p.id))),
        rows,
        note: p
            .unlisted_active_title
            .as_ref()
            .filter(|_| p.active_id.is_none())
            .map(|t| format!("In use: {t} (not saved)")),
        add: add_panel(&p.id, s, switches, busy),
        off: switches.message(Switch::Accounts),
        error: s.error.clone(),
    }
}

pub fn page(
    provider: &str,
    s: &Snapshot,
    switches: &Switches,
    busy: bool,
    now: f64,
    zone: Zone,
) -> Page {
    if provider == CLAUDE_CODE {
        return claude_page(s, switches, busy, now, zone);
    }
    match s.providers.providers.iter().find(|p| p.id == provider) {
        Some(p) => provider_page(p, s, switches, busy, now, zone),
        None => Page {
            provider: provider.to_owned(),
            title: title_of(provider),
            empty: Some(unless_lost(s, empty_text(provider))),
            rows: Vec::new(),
            note: None,
            add: add_panel(provider, s, switches, busy),
            off: switches.message(Switch::Accounts),
            error: s.error.clone(),
        },
    }
}

pub fn initial(email: &str) -> String {
    email
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".into())
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
