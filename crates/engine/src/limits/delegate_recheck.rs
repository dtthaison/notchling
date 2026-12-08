use super::delegate_quota::{DelegateQuota, Entry};
use super::report::UsageReport;
use crate::delegate::options::Tool;
use crate::delegate::quota::{pool_matches, FRESH_AGE_SECS, FULL_AT};

pub struct Reading<'a> {
    pub active: Option<&'a str>,
    pub report: Option<&'a UsageReport>,
    pub reached: bool,
    pub needs_login: bool,
}

#[derive(Debug, Default)]
pub struct Rechecked {
    pub cleared: Vec<Entry>,
    pub kept: Vec<(Entry, &'static str)>,
}

pub fn judge(
    entry: &Entry,
    tool: Tool,
    reading: &Reading<'_>,
    now: f64,
) -> Result<(), &'static str> {
    if reading.active != Some(entry.account.as_str()) {
        return Err("not_in_use");
    }
    let Some(report) = reading.report else {
        return Err("no_reading");
    };
    if reading.needs_login {
        return Err("signed_out");
    }
    if now - report.fetched > FRESH_AGE_SECS {
        return Err("stale");
    }
    if entry
        .quota
        .recorded_at
        .is_some_and(|recorded| report.fetched <= recorded)
    {
        return Err("older_than_hit");
    }
    if tool == Tool::Codex && reading.reached {
        return Err("limit_reached");
    }
    let full = report
        .groups
        .iter()
        .filter(|group| {
            tool == Tool::Codex
                || group
                    .name
                    .as_deref()
                    .is_some_and(|name| pool_matches(&entry.quota.out.pool, name))
        })
        .flat_map(|group| group.bars.iter())
        .any(|bar| bar.percent >= FULL_AT && bar.resets_at.is_none_or(|at| at > now));
    if full {
        Err("pool_full")
    } else {
        Ok(())
    }
}

pub fn recheck(
    quota: &DelegateQuota,
    tool: Tool,
    reading: &Reading<'_>,
    now: f64,
) -> Rechecked {
    let mut done = Rechecked::default();
    for entry in quota.hits(now) {
        match judge(&entry, tool, reading, now) {
            Ok(()) => {
                quota.forget(entry.id);
                done.cleared.push(entry);
            }
            Err(reason) => done.kept.push((entry, reason)),
        }
    }
    done
}
