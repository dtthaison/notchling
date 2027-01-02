use super::*;
use crate::delegate::choice::learn::rise;
use crate::delegate::choice::plain_usual;
use crate::delegate::choice::replay::{Plan, STEP};
use crate::limits::logic::RESET_TIE;
use std::collections::BTreeMap;

const WEEK: f64 = 7.0 * DAY;
const SESSION: f64 = 5.0 * HOUR;
const WHOLE: f64 = 100.0;
const LEAST_RISE: f64 = 5.0;
const LEAST_USED: f64 = 10.0;

pub(super) type Covers = (f64, f64);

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
    pub reading: usize,
    pub rise: usize,
    pub endless: usize,
    pub median: usize,
    pub plain: usize,
    pub raised: usize,
}

#[derive(Clone, Copy)]
enum Size {
    Reading(f64),
    Rise(f64),
    Endless,
}

impl Size {
    fn whole(self) -> f64 {
        match self {
            Size::Reading(size) | Size::Rise(size) => size,
            Size::Endless => f64::INFINITY,
        }
    }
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
    let mut all: Vec<f64> = Vec::new();
    for end in windows {
        let mut began = end - WEEK;
        match all.last_mut() {
            Some(last) if *last - began > RESET_TIE => *last = began,
            Some(last) => {
                let (last, next) = (*last, all.len());
                while began - last > RESET_TIE {
                    all.insert(next, began);
                    began -= WEEK;
                }
            }
            None => {}
        }
        all.push(end);
    }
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

    fn most_in(&self, length: f64, (from, to): (f64, f64)) -> f64 {
        let before = |at: f64| self.at.partition_point(|own| *own < at);
        (before(from)..before(to))
            .map(|first| {
                let end = before(to.min(self.at[first] + length));
                self.until[end] - self.until[first]
            })
            .fold(0.0, f64::max)
    }
}

fn of_one_reading(read: &[&ReadingRow], work: &Work, covers: Covers) -> [Option<f64>; 2] {
    let size = |used: Option<f64>, ends: Option<f64>, at: f64, length: f64| {
        let (used, ends) = (used?, ends?);
        let began = ends - length;
        let inside = (began..ends).contains(&at);
        let covered = covers.0 <= began && at <= covers.1;
        let done = work.between(began, at);
        (used >= LEAST_USED && inside && covered && done > 0.0).then(|| done / used * WHOLE)
    };
    let newest = || read.iter().rev();
    [
        newest().find_map(|one| size(one.session, one.session_resets_at, one.at, SESSION)),
        newest().find_map(|one| size(one.week, one.week_resets_at, one.at, WEEK)),
    ]
}

fn of_the_rise(read: &[&ReadingRow], work: &Work) -> [Option<f64>; 2] {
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
    sizes: Vec<(String, Option<Size>, f64)>,
    usual: f64,
    percent: f64,
    found: &mut Found,
) -> Vec<f64> {
    let mut of_tool: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    for (tool, size, _) in &sizes {
        let known = size.map(Size::whole).filter(|size| size.is_finite());
        of_tool.entry(tool).or_default().extend(known);
    }
    sizes
        .iter()
        .map(|(tool, size, most)| {
            let middle = || median(of_tool.get(tool.as_str())?.clone());
            let (count, whole) = match (size, middle()) {
                (Some(size), _) => {
                    let count = match size {
                        Size::Reading(_) => &mut found.reading,
                        Size::Rise(_) => &mut found.rise,
                        Size::Endless => &mut found.endless,
                    };
                    (count, size.whole())
                }
                (None, Some(middle)) => (&mut found.median, middle),
                (None, None) => (&mut found.plain, usual * WHOLE / percent),
            };
            *count += 1;
            found.raised += usize::from(*most > whole);
            whole.max(*most)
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
    (span, covers): ((f64, f64), Covers),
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
        let risen = of_the_rise(read, work).map(|size| size.map(Size::Rise));
        let seen = of_one_reading(read, work, covers).map(|size| size.map(Size::Reading));
        let [session, week] = [seen[0].or(risen[0]), seen[1].or(risen[1])];
        let endless = !read.is_empty() && read.iter().all(|one| one.session.is_none());
        sessions.push((
            seat.tool.clone(),
            session.or(endless.then_some(Size::Endless)),
            work.most_in(SESSION, span),
        ));
        weeks.push((seat.tool.clone(), week, work.most_in(WEEK, span)));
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
