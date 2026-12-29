use notchling_engine::limits::report::UsageReport;
use notchling_locale as t;
use serde_json::Value;
use std::collections::BTreeMap;

use super::codex_folder::FolderOwner;
use super::menu::{AccountMenu, Entry, Place, Target};
use super::model::CODEX;
use super::store::Snapshot;
use super::wire::{CodexLaneAccount, Provider, ProviderAccount};
use crate::acting::Request;
use crate::chat::limit_ring::codex_limits;
use crate::chat::sidebar::RowAccount;
use crate::sheets::new_session::ToolLanes;
use crate::tools::live::{parse_session_account, SessionAccount};

pub fn tool_lanes(s: &Snapshot) -> BTreeMap<String, ToolLanes> {
    let mut map = BTreeMap::new();
    let opaque = s
        .codex_accounts
        .iter()
        .filter(|a| a.signed_in != Some(false))
        .filter_map(|a| {
            let id = a.opaque_id.as_deref().filter(|id| !id.is_empty())?;
            Some((a.id.clone(), id.to_owned()))
        })
        .collect();
    map.insert(
        CODEX.to_owned(),
        ToolLanes {
            supported: s.codex_lanes_supported,
            opaque,
        },
    );
    map
}

pub fn lane_organizations(s: &Snapshot) -> BTreeMap<String, Option<String>> {
    s.codex_accounts
        .iter()
        .filter_map(|a| Some((a.opaque_id.clone()?, a.organization.clone())))
        .collect()
}

enum Offered<'a> {
    Organization(Option<&'a str>),
    All(Option<&'a FolderOwner>),
}

impl Offered<'_> {
    fn lists(&self, account: &CodexLaneAccount) -> bool {
        match self {
            Offered::All(_) => true,
            Offered::Organization(own) => own.is_some() && account.organization.as_deref() == *own,
        }
    }

    fn refuses(&self, account: &CodexLaneAccount) -> Option<&'static str> {
        match self {
            Offered::All(owner) => owner.as_ref()?.refuses(account.organization.as_deref()),
            Offered::Organization(_) => None,
        }
    }
}

fn provider(s: &Snapshot) -> Option<&Provider> {
    s.providers.providers.iter().find(|p| p.id == CODEX)
}

fn saved<'a>(s: &'a Snapshot, raw: &str) -> Option<&'a ProviderAccount> {
    provider(s)?.accounts.iter().find(|a| a.id == raw)
}

fn email(s: &Snapshot, raw: &str) -> Option<String> {
    saved(s, raw)
        .map(|a| a.email.clone())
        .filter(|email| !email.is_empty())
}

fn pinned_lane<'a>(s: &'a Snapshot, pinned: &SessionAccount) -> Option<&'a CodexLaneAccount> {
    s.codex_accounts
        .iter()
        .find(|a| a.opaque_id.as_deref() == Some(pinned.id.as_str()))
}

fn active_raw(s: &Snapshot) -> Option<&str> {
    provider(s)?.active_id.as_deref()
}

fn raw_id<'a>(s: &'a Snapshot, pinned: Option<&SessionAccount>) -> Option<&'a str> {
    match pinned {
        Some(pinned) => pinned_lane(s, pinned).map(|a| a.id.as_str()),
        None => active_raw(s),
    }
}

fn organization_of<'a>(s: &'a Snapshot, raw: Option<&str>) -> Option<&'a str> {
    let raw = raw?;
    let account = s.codex_accounts.iter().find(|a| a.id == raw)?;
    account.organization.as_deref()
}

pub fn account_label(s: &Snapshot, pinned: Option<&SessionAccount>) -> Option<String> {
    let Some(pinned) = pinned else {
        return saved(s, active_raw(s)?).map(|a| a.email.clone());
    };
    let lane = pinned_lane(s, pinned);
    let own = lane.and_then(|a| email(s, &a.id));
    let masked = lane
        .map(|a| a.label.clone())
        .filter(|label| !label.is_empty());
    Some(own.or(masked).unwrap_or_else(|| pinned.label.clone()))
}

fn menu_supported(s: &Snapshot, pinned: Option<&SessionAccount>) -> bool {
    s.codex_lanes_supported && (pinned.is_some() || s.codex_accounts.len() > 1)
}

fn limit_detail(account: &CodexLaneAccount, s: &Snapshot) -> Option<String> {
    let report = newest_report(s, &account.id)?;
    let parts: Vec<String> = codex_limits(&report)
        .iter()
        .map(|limit| {
            let left = (100.0 - limit.percent).clamp(0.0, 100.0).round() as i64;
            t::chat::codex_limit_summary(&limit.name, &left.to_string())
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(" \u{b7} "))
}

fn follow_refused(
    s: &Snapshot,
    pinned: &SessionAccount,
    session: Option<&str>,
) -> Option<&'static str> {
    let active = active_raw(s)?;
    match (session, organization_of(s, Some(active))) {
        (Some(session), Some(active)) if session == active => None,
        (Some(_), Some(_)) => Some(t::chat::codex_move_other_organization()),
        (None, _) if pinned_lane(s, pinned).is_none() => None,
        _ => Some(t::chat::codex_move_unknown_organization()),
    }
}

pub fn draft_account_menu(
    s: &Snapshot,
    pinned: Option<&SessionAccount>,
    owner: Option<&FolderOwner>,
) -> Option<AccountMenu> {
    if !menu_supported(s, pinned) {
        return None;
    }
    build_menu(
        s,
        pinned,
        &Offered::All(owner),
        false,
        t::chat::codex_draft_menu_header(),
        t::chat::codex_draft_menu_note(),
    )
}

pub fn account_menu(
    s: &Snapshot,
    pinned: Option<&SessionAccount>,
    recorded: Option<&str>,
    running: bool,
) -> Option<AccountMenu> {
    if !menu_supported(s, pinned) {
        return None;
    }
    let organization =
        organization_of(s, raw_id(s, pinned)).or(recorded.filter(|_| pinned.is_some()));
    build_menu(
        s,
        pinned,
        &Offered::Organization(organization),
        running,
        t::chat::codex_menu_header(),
        t::chat::codex_move_note(),
    )
}

fn build_menu(
    s: &Snapshot,
    pinned: Option<&SessionAccount>,
    offered: &Offered,
    running: bool,
    header: &'static str,
    note: &'static str,
) -> Option<AccountMenu> {
    let wait = running.then(t::chat::codex_move_wait_turn);
    let refused = match offered {
        Offered::All(_) => None,
        Offered::Organization(own) => pinned.and_then(|pinned| follow_refused(s, pinned, *own)),
    };
    let mut targets = vec![Target {
        title: t::chat::codex_follow_active().to_owned(),
        place: Place::Active,
        account: None,
    }];
    let mut details = vec![None];
    let mut disabled = vec![wait.or(refused)];
    let mut current = pinned.is_none().then_some(0);
    let listed = s.codex_accounts.iter().filter(|a| offered.lists(a));
    for account in listed {
        let opaque = account.opaque_id.clone().unwrap_or_default();
        if pinned.is_some_and(|p| p.id == opaque) {
            current = Some(targets.len());
        }
        let (detail, why) = if account.signed_in == Some(false) {
            (
                Some(t::chat::codex_menu_signed_out().to_owned()),
                Some(t::chat::codex_account_signed_out()),
            )
        } else if opaque.is_empty() {
            (
                Some(t::chat::codex_menu_unavailable().to_owned()),
                Some(t::chat::codex_account_unavailable()),
            )
        } else {
            (limit_detail(account, s), offered.refuses(account))
        };
        targets.push(Target {
            title: email(s, &account.id).unwrap_or_else(|| account.label.clone()),
            place: Place::Account(opaque),
            account: Some(account.id.clone()),
        });
        details.push(detail);
        disabled.push(wait.or(why));
    }
    let mut entries = vec![Entry::Header(header)];
    entries.extend((0..targets.len()).map(|index| Entry::Target {
        index,
        current: current == Some(index),
    }));
    entries.push(Entry::Note(wait.unwrap_or(note)));
    entries.push(Entry::Separator);
    entries.push(Entry::AddAccount);
    Some(AccountMenu {
        label: account_label(s, pinned).unwrap_or_default(),
        lane: None,
        tooltip: t::chat::codex_account_tip().to_owned(),
        targets,
        entries,
        details,
        disabled,
    })
}

pub fn move_request(id: &str, place: &Place) -> Option<Request> {
    let account = match place {
        Place::Active => "active",
        Place::Account(opaque) if !opaque.is_empty() => opaque,
        Place::Account(_) | Place::Main | Place::Lane(_) | Place::Saved(_) => return None,
    };
    Some(Request::move_codex_session(id, account))
}

pub fn parse_move_reply(reply: &Value) -> Result<Option<SessionAccount>, &'static str> {
    match reply.get("account") {
        Some(Value::Null) => Ok(None),
        _ => parse_session_account(reply)
            .map(Some)
            .ok_or_else(t::chat::codex_move_bad_reply),
    }
}

fn newest_report(s: &Snapshot, raw: &str) -> Option<UsageReport> {
    let listed = s
        .codex_accounts
        .iter()
        .find(|a| a.id == raw)
        .and_then(|a| a.limits.as_ref())
        .filter(|_| s.providers.accounts_on);
    let read = s.usage.get(CODEX).and_then(|reports| reports.get(raw));
    [read, listed]
        .into_iter()
        .flatten()
        .max_by(|a, b| a.fetched.total_cmp(&b.fetched))
        .cloned()
}

pub fn limits_for_session(
    s: &Snapshot,
    pinned: Option<&SessionAccount>,
) -> Option<(UsageReport, Option<String>)> {
    let raw = raw_id(s, pinned)?;
    let report = newest_report(s, raw)?;
    Some((report, saved(s, raw).and_then(|a| a.plan.clone())))
}

pub fn row_account(s: &Snapshot, pinned: Option<&SessionAccount>) -> Option<RowAccount> {
    let text = account_label(s, pinned).filter(|text| !text.is_empty())?;
    let extra = pinned.is_some_and(|pinned| {
        pinned_lane(s, pinned).is_none_or(|a| Some(a.id.as_str()) != active_raw(s))
    });
    Some(RowAccount { text, lane: extra })
}

#[cfg(test)]
#[path = "codex_menu_tests.rs"]
mod tests;
