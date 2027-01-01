use super::order::limit;
use super::room::one_fits;
use super::{plain_usual, Amount, Closed, Cost, Job, Kept, Seat, Usual, DAY};
use crate::limits::logic::RESET_TIE;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const LOOK_BACK: f64 = 14.0 * DAY;
pub const ENOUGH: usize = 5;
pub const UNKNOWN_KEPT: f64 = 30.0;
const KNOWN_AFTER: f64 = 7.0 * DAY;
const BUSY_MARK: f64 = 0.9;
const FENCE: f64 = 1.5;
const NEAR: f64 = 3_600.0;
const FRESH: f64 = 600.0;
const LEAST_COST: f64 = 0.25;
const MOST_COST: f64 = 4.0;
const ROUNDING: f64 = 1e-6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum End {
    Well,
    Badly,
    Limit,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobRow {
    pub began: f64,
    pub ended: f64,
    pub role: String,
    pub special: bool,
    pub model: String,
    pub maker: String,
    pub account: String,
    #[serde(default)]
    pub pool: String,
    #[serde(default)]
    pub written_by: Option<String>,
    #[serde(default)]
    pub work: Option<f64>,
    #[serde(default = "whole")]
    pub part: f64,
    #[serde(default)]
    pub beside_chat: bool,
    pub end: End,
}

fn whole() -> f64 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRow {
    pub began: f64,
    pub ended: f64,
    pub account: String,
    pub work: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingRow {
    pub at: f64,
    pub account: String,
    #[serde(default)]
    pub pool: String,
    #[serde(default)]
    pub session: Option<f64>,
    #[serde(default)]
    pub week: Option<f64>,
    #[serde(default)]
    pub session_resets_at: Option<f64>,
    #[serde(default)]
    pub week_resets_at: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Rows {
    pub jobs: Vec<JobRow>,
    pub chat: Vec<ChatRow>,
    pub readings: Vec<ReadingRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Special {
    pub role: String,
    pub needs: Vec<String>,
    pub by_another: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Rate {
    usual: f64,
    busy: f64,
}

type Key = (String, String);
type Pair = (Option<f64>, Option<f64>);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Learned {
    usual: BTreeMap<Key, Usual>,
    worth: BTreeMap<Key, Pair>,
    cost: BTreeMap<(Key, Key), Pair>,
    special: BTreeMap<String, BTreeMap<Option<String>, Rate>>,
    seen_enough: bool,
    chat: BTreeMap<String, Rate>,
}

fn mark(sorted: &[f64], share: f64) -> f64 {
    let at = (share * sorted.len() as f64).ceil() as usize;
    let last = sorted.len().saturating_sub(1);
    sorted
        .get(at.saturating_sub(1).min(last))
        .copied()
        .unwrap_or_default()
}

fn without_outliers(mut samples: Vec<f64>) -> Option<Vec<f64>> {
    if samples.len() < ENOUGH {
        return None;
    }
    samples.sort_by(f64::total_cmp);
    let (low, high) = (mark(&samples, 0.25), mark(&samples, 0.75));
    let fence = (high - low) * FENCE;
    samples.retain(|one| (low - fence..=high + fence).contains(one));
    Some(samples)
}

fn enough(jobs: f64) -> bool {
    jobs + ROUNDING >= ENOUGH as f64
}

fn parts(jobs: &[&JobRow]) -> f64 {
    jobs.iter().map(|job| job.part).sum()
}

struct Spell<'a> {
    jobs: Vec<&'a JobRow>,
    start: &'a ReadingRow,
    end: &'a ReadingRow,
}

pub(in crate::delegate) fn rise(
    from: Option<f64>,
    to: Option<f64>,
    resets: [Option<f64>; 2],
    ended: f64,
) -> Option<f64> {
    let (from, to) = (from?, to?);
    let same = match resets {
        [Some(first), Some(last)] => first > ended && (last - first).abs() <= RESET_TIE,
        [Some(first), None] => first > ended,
        [None, _] => from == 0.0,
    };
    (same && to >= from).then_some(to - from)
}

impl Spell<'_> {
    fn plan(&self) -> Key {
        (self.start.account.clone(), self.start.pool.clone())
    }

    fn rises(&self) -> [Option<f64>; 2] {
        let (a, b) = (self.start, self.end);
        let sessions = [a.session_resets_at, b.session_resets_at];
        let weeks = [a.week_resets_at, b.week_resets_at];
        [
            rise(a.session, b.session, sessions, b.at),
            rise(a.week, b.week, weeks, b.at),
        ]
    }

    fn work(&self) -> Option<f64> {
        let work: Option<f64> = self.jobs.iter().map(|job| job.work).sum();
        work.filter(|work| *work > 0.0)
    }

    fn shares(&self) -> Option<Vec<f64>> {
        if let Some(all) = self.work() {
            let share = |job: &&JobRow| job.work.unwrap_or_default() / all;
            return Some(self.jobs.iter().map(share).collect());
        }
        let first = self.jobs.first()?;
        let alike = self.jobs.iter().all(|job| {
            (&job.role, &job.model) == (&first.role, &first.model)
                && job.end == End::Well
                && job.part > 0.0
        });
        let all = parts(&self.jobs);
        alike.then(|| self.jobs.iter().map(|job| job.part / all).collect())
    }
}

fn spells(rows: &Rows) -> Vec<Spell<'_>> {
    let mut readings: BTreeMap<(&str, &str), Vec<&ReadingRow>> = BTreeMap::new();
    for one in &rows.readings {
        let plan = (one.account.as_str(), one.pool.as_str());
        readings.entry(plan).or_default().push(one);
    }
    let mut of_account: BTreeMap<&str, Vec<&JobRow>> = BTreeMap::new();
    for job in rows.jobs.iter().filter(|job| !job.account.is_empty()) {
        of_account.entry(&job.account).or_default().push(job);
    }
    of_account
        .into_iter()
        .flat_map(|(account, jobs)| {
            let chat: Vec<&ChatRow> = rows
                .chat
                .iter()
                .filter(|chat| chat.account == account)
                .collect();
            spells_of(jobs, &chat, &readings)
        })
        .collect()
}

fn spells_of<'a>(
    mut jobs: Vec<&'a JobRow>,
    chat: &[&ChatRow],
    readings: &BTreeMap<(&str, &str), Vec<&'a ReadingRow>>,
) -> Vec<Spell<'a>> {
    jobs.sort_by(|a, b| a.began.total_cmp(&b.began));
    let mut groups: Vec<(f64, f64, Vec<&JobRow>)> = Vec::new();
    for job in jobs {
        match groups.last_mut() {
            Some((_, ended, group)) if job.began < *ended => {
                *ended = ended.max(job.ended);
                group.push(job);
            }
            _ => groups.push((job.began, job.ended, vec![job])),
        }
    }
    let edges: Vec<(f64, f64)> = groups.iter().map(|(a, b, _)| (*a, *b)).collect();
    let found = groups.into_iter().enumerate().filter_map(|(at, group)| {
        let (began, ended, jobs) = group;
        let last = at.checked_sub(1).and_then(|at| edges.get(at));
        let after = last
            .map_or(f64::MIN, |(_, ended)| *ended)
            .max(began - FRESH);
        let next = edges.get(at + 1);
        let before = next.map_or(f64::MAX, |(began, _)| *began).min(ended + NEAR);
        let first = jobs.first()?;
        let own = readings.get(&(first.account.as_str(), first.pool.as_str()))?;
        let start = own
            .iter()
            .filter(|one| one.at <= began && one.at >= after)
            .max_by(|a, b| a.at.total_cmp(&b.at))?;
        let end = own
            .iter()
            .filter(|one| one.at >= ended && one.at <= before)
            .min_by(|a, b| a.at.total_cmp(&b.at))?;
        let alone = |job: &&JobRow| job.pool == first.pool && !job.beside_chat;
        let alone = jobs.iter().all(alone);
        let chatted = chat
            .iter()
            .any(|chat| chat.began < end.at && chat.ended > start.at);
        (alone && !chatted).then_some(Spell { jobs, start, end })
    });
    found.collect()
}

#[derive(Clone, Copy, Default)]
struct Sum {
    seen: usize,
    weight: f64,
    rose: f64,
}

impl Sum {
    fn add(&mut self, weight: f64, rose: f64) {
        self.seen += 1;
        self.weight += weight;
        self.rose += rose;
    }
}

fn costs(spells: &[Spell<'_>]) -> BTreeMap<(Key, Key), Pair> {
    let mut sums: BTreeMap<(Key, Key), [Sum; 2]> = BTreeMap::new();
    for spell in spells {
        let shares = spell.shares().unwrap_or_default();
        for (job, share) in spell.jobs.iter().zip(shares) {
            if job.end != End::Well || job.part <= 0.0 {
                continue;
            }
            let kind = (job.role.clone(), job.model.clone());
            let own = sums.entry((kind, spell.plan())).or_default();
            for (sum, rose) in own.iter_mut().zip(spell.rises()) {
                if let Some(rose) = rose {
                    sum.add(job.part, rose * share);
                }
            }
        }
    }
    let each = |sum: Sum| enough(sum.weight).then(|| sum.rose / sum.weight);
    sums.into_iter()
        .map(|(key, [session, week])| (key, (each(session), each(week))))
        .collect()
}

fn worths(spells: &[Spell<'_>]) -> BTreeMap<Key, Pair> {
    let mut sums: BTreeMap<Key, [Sum; 2]> = BTreeMap::new();
    for spell in spells {
        let Some(work) = spell.work() else {
            continue;
        };
        let own = sums.entry(spell.plan()).or_default();
        for (sum, rose) in own.iter_mut().zip(spell.rises()) {
            if let Some(rose) = rose {
                sum.add(work, rose);
            }
        }
    }
    let each = |sum: Sum| (sum.seen >= ENOUGH && sum.rose > 0.0).then(|| sum.weight / sum.rose);
    sums.into_iter()
        .map(|(plan, [session, week])| (plan, (each(session), each(week))))
        .collect()
}

fn usual_of(model: &str, jobs: &[&JobRow]) -> Usual {
    let mut usual = plain_usual(model);
    let works: Vec<f64> = jobs
        .iter()
        .filter(|job| job.end == End::Well && job.part >= whole())
        .filter_map(|job| job.work)
        .collect();
    if let Some(kept) = without_outliers(works) {
        usual.middle.work = Some(mark(&kept, 0.5));
        usual.mark.work = Some(mark(&kept, BUSY_MARK));
    }
    let count = |end: End| -> f64 {
        let ended = jobs.iter().filter(|job| job.end == end);
        ended.map(|job| job.part).sum()
    };
    let (well, badly) = (count(End::Well), count(End::Badly));
    if enough(well + badly) {
        usual.ends_well = well / (well + badly);
    }
    usual
}

fn rate(rows: impl Iterator<Item = (f64, f64)>, since: f64, now: f64) -> Rate {
    let days = ((now - since) / DAY).ceil().max(1.0) as usize;
    let mut per_day = vec![0.0; days];
    for (at, amount) in rows {
        let day = ((now - at) / DAY).floor().max(0.0) as usize;
        per_day[day.min(days - 1)] += amount;
    }
    let usual = per_day.iter().sum::<f64>() / days as f64;
    per_day.sort_by(f64::total_cmp);
    Rate {
        usual,
        busy: mark(&per_day, BUSY_MARK).max(usual),
    }
}

pub fn learn(rows: &Rows, now: f64) -> Learned {
    let since = now - LOOK_BACK;
    let mut rows = rows.clone();
    rows.jobs.retain(|job| job.began >= since);
    rows.chat.retain(|chat| chat.began >= since);
    rows.readings.retain(|reading| reading.at >= since);
    let first = rows
        .jobs
        .iter()
        .map(|job| job.began)
        .chain(rows.chat.iter().map(|chat| chat.began))
        .fold(now, f64::min);

    let mut by_model: BTreeMap<Key, Vec<&JobRow>> = BTreeMap::new();
    let mut by_kind: BTreeMap<String, Vec<&JobRow>> = BTreeMap::new();
    for job in &rows.jobs {
        by_model
            .entry((job.role.clone(), job.model.clone()))
            .or_default()
            .push(job);
        if job.special && matches!(job.end, End::Well | End::Badly) {
            by_kind.entry(job.role.clone()).or_default().push(job);
        }
    }
    let special = by_kind
        .into_iter()
        .filter(|(_, jobs)| enough(parts(jobs)))
        .map(|(role, jobs)| {
            let writers: BTreeSet<Option<String>> =
                jobs.iter().map(|job| job.written_by.clone()).collect();
            let rates = writers
                .into_iter()
                .map(|writer| {
                    let of_writer = jobs
                        .iter()
                        .filter(|job| job.written_by == writer)
                        .map(|job| (job.began, job.part));
                    let rate = rate(of_writer, first, now);
                    (writer, rate)
                })
                .collect();
            (role, rates)
        })
        .collect();
    let mut chats: BTreeMap<String, Vec<(f64, f64)>> = BTreeMap::new();
    for chat in &rows.chat {
        chats
            .entry(chat.account.clone())
            .or_default()
            .push((chat.began, chat.work));
    }
    let spells = spells(&rows);
    let all: Vec<&JobRow> = rows.jobs.iter().collect();
    Learned {
        usual: by_model
            .into_iter()
            .map(|(key, jobs)| {
                let usual = usual_of(&key.1, &jobs);
                (key, usual)
            })
            .collect(),
        worth: worths(&spells),
        cost: costs(&spells),
        special,
        seen_enough: enough(parts(&all)) && now - first >= KNOWN_AFTER,
        chat: chats
            .into_iter()
            .filter(|(_, rows)| rows.len() >= ENOUGH)
            .map(|(account, rows)| (account, rate(rows.into_iter(), first, now)))
            .collect(),
    }
}

impl Learned {
    pub fn usual(&self, role: &str, model: &str) -> Usual {
        let known = |model: &str| self.usual.get(&(role.to_string(), model.to_string()));
        known(model).or_else(|| known("")).map_or_else(
            || plain_usual(model),
            |usual| Usual {
                model: model.to_string(),
                ..usual.clone()
            },
        )
    }

    pub fn usual_on(&self, role: &str, model: &str, (account, pool): (&str, &str)) -> Usual {
        let usual = self.usual(role, model);
        let plain = plain_usual(model).mark;
        let plan = (account.to_string(), pool.to_string());
        let of = |model: &str| {
            let kind = (role.to_string(), model.to_string());
            self.cost.get(&(kind, plan.clone())).copied()
        };
        let (session, week) = of(model).or_else(|| of("")).unwrap_or_default();
        let (of_session, of_week) = self.worth(account, pool);
        let held = |by_work: Option<f64>, learned: Option<f64>, plain: f64| {
            by_work.or(learned).map_or(plain, |cost| {
                cost.clamp(plain * LEAST_COST, plain * MOST_COST)
            })
        };
        let on = |work: Option<f64>| {
            let by_work = |worth: Option<f64>| work.zip(worth).map(|(work, worth)| work / worth);
            Cost {
                work: None,
                session: held(by_work(of_session), session, plain.session),
                week: held(by_work(of_week), week, plain.week),
            }
        };
        Usual {
            middle: Cost {
                work: usual.middle.work,
                ..on(usual.middle.work)
            },
            mark: on(usual.mark.work),
            ..usual
        }
    }

    pub fn worth(&self, account: &str, pool: &str) -> Pair {
        self.worth
            .get(&(account.to_string(), pool.to_string()))
            .copied()
            .unwrap_or_default()
    }

    pub fn job(&self, job: Job, seats: &mut [Seat]) -> Job {
        for seat in seats {
            let models = seat.offers.iter().map(|offer| &offer.model);
            seat.usual = models
                .map(|model| self.usual_on(&job.role, model, seat.plan()))
                .collect();
        }
        job
    }

    fn can_do(
        &self,
        seat: &Seat,
        kind: &Special,
        writer: Option<&str>,
        now: f64,
    ) -> Option<String> {
        let writer = writer.filter(|_| kind.by_another);
        let shut = matches!(seat.closed, Some(Closed::Off | Closed::SignedOut));
        if shut || limit(seat, now).is_some() {
            return None;
        }
        if !kind.needs.iter().all(|need| seat.abilities.contains(need)) {
            return None;
        }
        seat.offers
            .iter()
            .filter(|offer| offer.roles.contains(&kind.role))
            .filter(|offer| Some(offer.maker.as_str()) != writer)
            .find(|offer| {
                let usual = self.usual_on(&kind.role, &offer.model, seat.plan());
                one_fits(seat, &usual, now)
            })
            .map(|offer| offer.model.clone())
    }

    pub fn fill(&self, seats: &mut [Seat], kinds: &[Special], main_maker: Option<&str>, now: f64) {
        for seat in seats.iter_mut() {
            let (account, pool) = seat.plan();
            let (session, week) = self.worth(account, pool);
            if let Some(window) = &mut seat.session {
                window.worth = window.worth.or(session);
            }
            if let Some(window) = &mut seat.week {
                window.worth = window.worth.or(week);
            }
            seat.chat = self.chat_of(seat);
        }
        let needed: Vec<Kept> = seats
            .iter()
            .map(|seat| self.needed_of(seat, seats, kinds, main_maker, now))
            .collect();
        for (seat, needed) in seats.iter_mut().zip(needed) {
            seat.needed = needed;
        }
    }

    fn chat_of(&self, seat: &Seat) -> Kept {
        if !seat.main {
            return Kept::Nothing;
        }
        let known = [seat.session, seat.week]
            .into_iter()
            .flatten()
            .all(|window| window.worth.is_some());
        match self.chat.get(seat.plan().0).filter(|_| known) {
            Some(rate) => Kept::Daily {
                usual: Amount::work(rate.usual, 0.0),
                busy: Amount::work(rate.busy, 0.0),
            },
            None => Kept::Share(UNKNOWN_KEPT),
        }
    }

    fn needed_of(
        &self,
        seat: &Seat,
        seats: &[Seat],
        kinds: &[Special],
        main_maker: Option<&str>,
        now: f64,
    ) -> Kept {
        let mut share = 0.0_f64;
        let mut daily: Option<(Amount, Amount)> = None;
        let able = |kind: &Special, writer: Option<&str>| {
            let able = |other: &&Seat| self.can_do(other, kind, writer, now).is_some();
            seats.iter().filter(able).count().max(1) as f64
        };
        for kind in kinds {
            let Some(rates) = self.special.get(&kind.role) else {
                if !self.seen_enough && self.can_do(seat, kind, main_maker, now).is_some() {
                    share = share.max(UNKNOWN_KEPT / able(kind, main_maker));
                }
                continue;
            };
            for (writer, rate) in rates {
                let writer = writer.as_deref().or(main_maker);
                let Some(model) = self.can_do(seat, kind, writer, now) else {
                    continue;
                };
                let able = able(kind, writer);
                let usual = self.usual_on(&kind.role, &model, seat.plan());
                let one = Amount::percent(usual.middle.week);
                let (usual, busy) = (one.times(rate.usual / able), one.times(rate.busy / able));
                daily = Some(match daily {
                    Some((a, b)) => (a.plus(usual), b.plus(busy)),
                    None => (usual, busy),
                });
            }
        }
        match daily {
            _ if share > 0.0 => Kept::Share(share),
            Some((usual, busy)) => Kept::Daily { usual, busy },
            None => Kept::Nothing,
        }
    }
}
