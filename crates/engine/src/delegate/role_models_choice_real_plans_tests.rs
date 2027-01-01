use super::*;
use crate::delegate::choice::learn::rise;
use crate::delegate::choice::plain_usual;
use crate::delegate::choice::replay::{Plan, STEP};
use crate::limits::logic::RESET_TIE;
use std::collections::BTreeMap;

const WEEK: f64 = 7.0 * DAY;
const WHOLE: f64 = 100.0;
const LEAST_RISE: f64 = 5.0;

pub(super) struct Spent {
    pub tool: Tool,
    pub account: String,
    pub model: String,
    pub at: f64,
    pub work: f64,
    pub chat: bool,
}

pub(super) struct Read {
    pub tool: Tool,
    pub row: ReadingRow,
}

#[derive(Debug, Default)]
pub(super) struct Found {
    pub worked_out: usize,
    pub median: usize,
    pub plain: usize,
}

#[derive(Debug, Default)]
pub(super) struct Sizes {
    pub session: Found,
    pub week: Found,
    pub resets_unknown: usize,
}

pub(super) fn median(mut all: Vec<f64>) -> Option<f64> {
    all.sort_by(f64::total_cmp);
    let (low, high) = (all.len().checked_sub(1)? / 2, all.len() / 2);
    Some((all[low] + all[high]) / 2.0)
}

pub(super) fn resets(mut ends: Vec<f64>, (from, _): (f64, f64)) -> Option<Vec<f64>> {
    ends.sort_by(f64::total_cmp);
    let mut windows: Vec<f64> = Vec::new();
    for end in ends {
        match windows.last_mut() {
            Some(last) if end - *last <= RESET_TIE => *last = end,
            _ => windows.push(end),
        }
    }
    let next = windows.iter().skip(1).map(|end| end - WEEK);
    let next: Vec<f64> = next.chain([f64::MAX]).collect();
    let mut all: Vec<f64> = windows
        .iter()
        .zip(next)
        .map(|(end, began)| match end - began > RESET_TIE {
            true => began,
            false => *end,
        })
        .collect();
    let mut first = *all.first()?;
    while first - WEEK > from {
        first -= WEEK;
        all.insert(0, first);
    }
    while all.last().is_some_and(|last| *last <= from) {
        all.push(all[all.len() - 1] + WEEK);
    }
    all.retain(|at| *at > from);
    Some(all)
}

struct Work {
    at: Vec<f64>,
    until: Vec<f64>,
}

impl Work {
    fn of(mut all: Vec<(f64, f64)>) -> Work {
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut sum = 0.0;
        let until = [0.0].into_iter().chain(all.iter().map(|(_, work)| {
            sum += work;
            sum
        }));
        Work {
            until: until.collect(),
            at: all.iter().map(|(at, _)| *at).collect(),
        }
    }

    fn between(&self, after: f64, to: f64) -> f64 {
        let before = |at: f64| self.at.partition_point(|own| *own <= at);
        (self.until[before(to)] - self.until[before(after)]).max(0.0)
    }
}

fn worked_out(read: &[&ReadingRow], work: &Work) -> [Option<f64>; 2] {
    let mut sums = [(0.0, 0.0); 2];
    for pair in read.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let done = work.between(a.at, b.at);
        let sessions = [a.session_resets_at, b.session_resets_at];
        let weeks = [a.week_resets_at, b.week_resets_at];
        let rises = [
            rise(a.session, b.session, sessions, b.at),
            rise(a.week, b.week, weeks, b.at),
        ];
        for ((sum, risen), rose) in sums.iter_mut().zip(rises) {
            if let Some(rose) = rose {
                *sum += done;
                *risen += rose;
            }
        }
    }
    sums.map(|(done, rose)| (rose >= LEAST_RISE && done > 0.0).then(|| done / rose * WHOLE))
}

fn seat_of(seats: &[Place], spent: &Spent) -> Option<usize> {
    let own = || {
        let same = |seat: &Place| seat.tool == spent.tool.raw() && seat.key == spent.account;
        seats.iter().enumerate().filter(move |(_, seat)| same(seat))
    };
    let name = pool_name(spent.tool, &spent.model);
    own()
        .find(|(_, seat)| name.is_some_and(|name| pool_matches(name, &seat.pool)))
        .or_else(|| own().next())
        .map(|(at, _)| at)
}

fn filled(
    sizes: Vec<(String, Option<f64>)>,
    usual: f64,
    percent: f64,
    found: &mut Found,
) -> Vec<f64> {
    let mut of_tool: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    for (tool, size) in &sizes {
        let known = size.filter(|size| size.is_finite());
        of_tool.entry(tool).or_default().extend(known);
    }
    sizes
        .iter()
        .map(|(tool, size)| {
            let middle = || median(of_tool.get(tool.as_str())?.clone());
            match (size, middle()) {
                (Some(size), _) => {
                    found.worked_out += 1;
                    *size
                }
                (None, Some(middle)) => {
                    found.median += 1;
                    middle
                }
                (None, None) => {
                    found.plain += 1;
                    usual * WHOLE / percent
                }
            }
        })
        .collect()
}

fn chat_of(own: &[&Spent], (from, to): (f64, f64)) -> Vec<(f64, f64)> {
    let mut steps: BTreeMap<u64, f64> = BTreeMap::new();
    let chat = own.iter().filter(|one| one.chat);
    for one in chat.filter(|one| (from..to).contains(&one.at)) {
        *steps.entry(((one.at - from) / STEP) as u64).or_default() += one.work;
    }
    let at = |step: u64| from + step as f64 * STEP;
    steps
        .into_iter()
        .map(|(step, work)| (at(step), work))
        .collect()
}

fn used_at_start(read: &[&ReadingRow], work: &Work, week: f64, (from, first): (f64, f64)) -> f64 {
    let same_week = |ends: Option<f64>| ends.is_some_and(|ends| ends >= first - RESET_TIE);
    read.iter()
        .find(|one| one.at >= from && one.week.is_some() && same_week(one.week_resets_at))
        .filter(|one| one.at < first)
        .and_then(|one| Some(one.week? / WHOLE * week - work.between(from, one.at)))
        .map_or(0.0, |used| used.clamp(0.0, week))
}

pub(super) fn plans_of(
    seats: Vec<Place>,
    read: &[Read],
    spent: &[Spent],
    usual: f64,
    span: (f64, f64),
) -> (Vec<Plan>, Sizes) {
    let mut sizes = Sizes::default();
    let mut drawn: Vec<Vec<&Spent>> = seats.iter().map(|_| Vec::new()).collect();
    for one in spent {
        if let Some(at) = seat_of(&seats, one) {
            drawn[at].push(one);
        }
    }
    let works: Vec<Work> = drawn
        .iter()
        .map(|own| Work::of(own.iter().map(|one| (one.at, one.work)).collect()))
        .collect();
    let reads: Vec<Vec<&ReadingRow>> = seats
        .iter()
        .map(|seat| {
            let own = |one: &&Read| {
                let plan = (one.row.account.as_str(), one.row.pool.as_str());
                one.tool.raw() == seat.tool && plan == seat.plan()
            };
            let mut all: Vec<_> = read.iter().filter(own).map(|one| &one.row).collect();
            all.sort_by(|a, b| a.at.total_cmp(&b.at));
            all
        })
        .collect();
    let (mut sessions, mut weeks) = (Vec::new(), Vec::new());
    for ((seat, read), work) in seats.iter().zip(&reads).zip(&works) {
        let [session, week] = worked_out(read, work);
        let endless = !read.is_empty() && read.iter().all(|one| one.session.is_none());
        sessions.push((
            seat.tool.clone(),
            session.or(endless.then_some(f64::INFINITY)),
        ));
        weeks.push((seat.tool.clone(), week));
    }
    let usual_of = plain_usual("").middle;
    let sessions = filled(sessions, usual, usual_of.session, &mut sizes.session);
    let weeks = filled(weeks, usual, usual_of.week, &mut sizes.week);
    let mut plans = Vec::new();
    for (at, seat) in seats.into_iter().enumerate() {
        let (read, week_work) = (&reads[at], weeks[at]);
        let ends = read
            .iter()
            .filter(|one| one.week.is_some_and(|used| used > 0.0))
            .filter_map(|one| one.week_resets_at)
            .collect();
        let mut ends = resets(ends, span).unwrap_or_else(|| {
            sizes.resets_unknown += 1;
            vec![span.0 + WEEK]
        });
        let first = ends.remove(0);
        plans.push(Plan {
            seat,
            session_work: sessions[at],
            week_work,
            week_used: used_at_start(read, &works[at], week_work, (span.0, first)),
            week_resets_at: first,
            later_resets: ends,
            chat: chat_of(&drawn[at], span),
        });
    }
    (plans, sizes)
}
