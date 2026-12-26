use notchling_engine::logs::{AuditDir, AuditLine, MonthSnapshot};
use notchling_events::audit_check::Walk;
use notchling_events::audit_line::read_head;
use notchling_events::Seal;
use std::io;

const CHAIN_KIND: &str = "\"kind\":\"audit.chain_started\"";
const MARK_WINDOW: u64 = 4096;

pub(crate) type Months = Vec<(u32, Option<MonthSnapshot>)>;

#[derive(Clone)]
pub(crate) struct Mark {
    month: u32,
    size: u64,
    tail: Vec<u8>,
    chain_started: Option<u64>,
}

fn next_month(month: u32) -> u32 {
    if month % 100 >= 12 {
        (month / 100 + 1) * 100 + 1
    } else {
        month + 1
    }
}

pub(crate) fn months(dir: &AuditDir) -> Months {
    let present = dir.months().unwrap_or_default();
    let (Some(first), Some(last)) = (present.first().copied(), present.last().copied()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut month = first;
    while month <= last {
        if present.contains(&month) {
            out.push((month, dir.snapshot(month).ok()));
        } else {
            out.push((month, None));
        }
        month = next_month(month);
    }
    out
}

fn each_line(month: &MonthSnapshot, at: u64, mut take: impl FnMut(&AuditLine)) -> io::Result<()> {
    let mut lines = month.lines_from(at)?;
    while let Some(line) = lines.next_line()? {
        take(&line);
    }
    Ok(())
}

fn feed(walk: &mut Walk, line: &AuditLine) {
    if line.whole {
        walk.line(&line.text);
    } else {
        walk.unreadable_line();
    }
}

fn started(line: &AuditLine) -> Option<u64> {
    if !line.whole || !line.text.contains(CHAIN_KIND) {
        return None;
    }
    read_head(&line.text).map(|h| h.n)
}

fn mark(month: u32, snapshot: &MonthSnapshot, chain_started: Option<u64>) -> Mark {
    Mark {
        month,
        size: snapshot.size(),
        tail: snapshot
            .window(snapshot.size(), MARK_WINDOW)
            .unwrap_or_default(),
        chain_started,
    }
}

fn unchanged<'a>(marks: &'a [Mark], month: u32, snapshot: &MonthSnapshot) -> Option<&'a Mark> {
    let mark = marks.iter().find(|m| m.month == month)?;
    let appendable = mark.size == snapshot.size() || matches!(mark.tail.last(), None | Some(b'\n'));
    if mark.size > snapshot.size() || !appendable {
        return None;
    }
    (snapshot.window(mark.size, MARK_WINDOW).ok()? == mark.tail).then_some(mark)
}

pub(crate) fn walk_all(walk: &mut Walk, months: &Months) -> Vec<Mark> {
    let mut marks = Vec::new();
    for (month, snapshot) in months {
        let Some(snapshot) = snapshot else {
            walk.missing_month();
            continue;
        };
        let before = walk.clone();
        let mut chain_started = None;
        let read = each_line(snapshot, 0, |line| {
            feed(walk, line);
            chain_started = started(line).or(chain_started);
        });
        if read.is_ok() {
            marks.push(mark(*month, snapshot, chain_started));
        } else {
            *walk = before;
            walk.missing_month();
        }
    }
    marks
}

pub(crate) fn since(months: &Months, from: u64) -> Vec<(&MonthSnapshot, u64)> {
    let needle = format!("{{\"n\":{from},");
    months
        .iter()
        .filter_map(|(_, snapshot)| snapshot.as_ref())
        .filter_map(|snapshot| {
            let last = snapshot.last_line().ok()??;
            if read_head(&last)?.n < from {
                return None;
            }
            let at = snapshot.find(&needle).ok()?.map_or(0, |(at, _)| at);
            Some((snapshot, at))
        })
        .collect()
}

pub(crate) fn first_prev(selected: &[(&MonthSnapshot, u64)]) -> Option<Seal> {
    let (snapshot, at) = selected.first()?;
    let mut lines = snapshot.lines_from(*at).ok()?;
    let line = lines.next_line().ok()??;
    read_head(&line.text)?.prev
}

pub(crate) fn walk_from(walk: &mut Walk, selected: &[(&MonthSnapshot, u64)]) {
    for (snapshot, at) in selected {
        let before = walk.clone();
        if each_line(snapshot, *at, |line| feed(walk, line)).is_err() {
            *walk = before;
        }
    }
}

pub(crate) fn marks_after(months: &Months, old: &[Mark]) -> Vec<Mark> {
    months
        .iter()
        .filter_map(|(month, snapshot)| {
            let snapshot = snapshot.as_ref()?;
            let (at, mut chain_started) =
                unchanged(old, *month, snapshot).map_or((0, None), |m| (m.size, m.chain_started));
            each_line(snapshot, at, |line| {
                chain_started = started(line).or(chain_started);
            })
            .ok()?;
            Some(mark(*month, snapshot, chain_started))
        })
        .collect()
}

pub(crate) fn chain_started(marks: &[Mark]) -> Option<u64> {
    marks.iter().rev().find_map(|m| m.chain_started)
}
