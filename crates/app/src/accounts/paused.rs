use notchling_engine::limits::paused::Paused;
use notchling_engine::limits::report::UsageReport;
use notchling_engine::limits::text::{clock, Zone as TextZone};
use notchling_locale as t;

use super::limits::{LimitGroup, LimitNote, Zone};
use super::model::RowContent;
#[cfg(target_os = "macos")]
use super::store::Snapshot;
use crate::chat::message_meta::date_text;
#[cfg(target_os = "macos")]
use crate::sheets::new_session::{NewSession, Pick};

pub fn text(paused: &Paused, now: f64) -> String {
    if paused.other_account {
        return t::accounts::stats_paused_other().to_owned();
    }
    let Some(fetched) = paused.fetched else {
        return t::accounts::stats_paused().to_owned();
    };
    let minutes = (((now - fetched) / 60.0) as i64).max(1);
    if minutes < 60 {
        t::accounts::stats_paused_minutes(minutes)
    } else if minutes < 48 * 60 {
        t::accounts::stats_paused_hours(minutes / 60)
    } else {
        t::accounts::stats_paused_days(minutes / (24 * 60))
    }
}

pub fn row_text(paused: &Paused, now: f64, zone: Zone) -> String {
    if paused.other_account {
        return t::accounts::stats_paused_other().to_owned();
    }
    let Some(fetched) = paused.fetched else {
        return t::accounts::stats_paused_unread().to_owned();
    };
    let read = if now - fetched > DATED_AFTER {
        date_text(now, fetched, (zone.0)(fetched))
    } else {
        clock(fetched, now, TextZone(zone.0))
    };
    t::accounts::stats_paused_since(&read)
}

const DATED_AFTER: f64 = 6.0 * 86_400.0;

pub fn emptied(report: &UsageReport, now: f64) -> UsageReport {
    let mut report = report.clone();
    let fetched = report.fetched;
    for bar in report.groups.iter_mut().flat_map(|g| g.bars.iter_mut()) {
        if bar.resets_at.is_some_and(|at| at <= now && at > fetched) {
            bar.percent = 0.0;
            bar.resets_at = None;
        }
    }
    report
}

pub fn with_note(content: RowContent, paused: Option<&str>) -> RowContent {
    match (content, paused) {
        (RowContent::Limits(mut groups), Some(text)) => {
            groups.push(LimitGroup {
                name: None,
                lines: Vec::new(),
                notes: vec![LimitNote {
                    text: text.to_owned(),
                    warning: true,
                }],
            });
            RowContent::Limits(groups)
        }
        (content, _) => content,
    }
}

#[cfg(target_os = "macos")]
pub fn of_place(s: &Snapshot, config_dir: Option<&str>) -> Option<(String, Paused)> {
    let id = match config_dir {
        Some(dir) => {
            let lane = s.lanes.iter().find(|l| l.path == dir)?;
            match lane.account_id.as_deref().filter(|id| !id.is_empty()) {
                Some(id) => id.to_owned(),
                None => s
                    .claude
                    .accounts
                    .iter()
                    .find(|a| a.lane.as_deref() == Some(lane.name.as_str()))?
                    .id
                    .clone(),
            }
        }
        None => s.claude.active.clone()?,
    };
    let paused = *s.claude_usage.paused.get(&id)?;
    Some((id, paused))
}

#[cfg(target_os = "macos")]
pub fn pick(s: &Snapshot, account: &str) -> Pick {
    if let Some(lane) = s
        .lanes
        .iter()
        .find(|l| l.account_id.as_deref() == Some(account))
    {
        return Pick::Claude(Some(lane.path.clone()));
    }
    if s.claude.active.as_deref() == Some(account) {
        return Pick::Claude(None);
    }
    Pick::ClaudeSaved(account.to_owned())
}

#[cfg(target_os = "macos")]
impl NewSession {
    pub fn with_pick(mut self, wanted: Option<&Pick>) -> NewSession {
        let found = wanted.and_then(|w| self.accounts.iter().position(|a| &a.pick == w));
        if let Some(i) = found {
            self.pick_account(i);
        }
        self
    }
}

#[cfg(test)]
#[path = "paused_tests.rs"]
mod tests;
