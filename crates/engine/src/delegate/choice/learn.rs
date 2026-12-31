use super::order::limit;
use super::room::is_full;
use super::{plain_usual, Amount, Closed, Job, Kept, Seat, Usual, DAY};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const LOOK_BACK: f64 = 14.0 * DAY;
pub const ENOUGH: usize = 5;
pub const UNKNOWN_KEPT: f64 = 30.0;
const KNOWN_AFTER: f64 = 7.0 * DAY;
const BUSY_MARK: f64 = 0.9;
const FENCE: f64 = 1.5;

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
    pub end: End,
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Learned {
    usual: BTreeMap<Key, Usual>,
    worth: BTreeMap<Key, (Option<f64>, Option<f64>)>,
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

fn without_outliers<T>(mut samples: Vec<T>, value: impl Fn(&T) -> f64) -> Option<Vec<T>> {
    if samples.len() < ENOUGH {
        return None;
    }
    samples.sort_by(|a, b| value(a).total_cmp(&value(b)));
    let values: Vec<f64> = samples.iter().map(&value).collect();
    let (low, high) = (mark(&values, 0.25), mark(&values, 0.75));
    let fence = (high - low) * FENCE;
    samples.retain(|one| (low - fence..=high + fence).contains(&value(one)));
    Some(samples)
}

fn rise_of(rows: &Rows, job: &JobRow) -> Option<(Option<f64>, Option<f64>)> {
    let overlaps = |began: f64, ended: f64| began < job.ended && ended > job.began;
    let others = rows
        .jobs
        .iter()
        .filter(|other| other.account == job.account && overlaps(other.began, other.ended))
        .count();
    let chatted = rows
        .chat
        .iter()
        .any(|chat| chat.account == job.account && overlaps(chat.began, chat.ended));
    if others != 1 || chatted {
        return None;
    }
    let read = |at: f64| {
        rows.readings
            .iter()
            .find(|one| (one.at, &one.account, &one.pool) == (at, &job.account, &job.pool))
    };
    let (start, end) = (read(job.began)?, read(job.ended)?);
    let rose = |start: Option<f64>, end: Option<f64>| {
        let rose = end? - start?;
        (rose > 0.0).then_some(rose)
    };
    Some((rose(start.session, end.session), rose(start.week, end.week)))
}

fn usual_of(model: &str, jobs: &[&JobRow], rows: &Rows) -> Usual {
    let mut usual = plain_usual(model);
    let works: Vec<f64> = jobs
        .iter()
        .filter(|job| job.end == End::Well)
        .filter_map(|job| job.work)
        .collect();
    if let Some(kept) = without_outliers(works, |work| *work) {
        usual.middle.work = Some(mark(&kept, 0.5));
        usual.mark.work = Some(mark(&kept, BUSY_MARK));
    }
    let rises: Vec<(Option<f64>, Option<f64>)> = jobs
        .iter()
        .filter(|job| job.end == End::Well)
        .filter_map(|job| rise_of(rows, job))
        .collect();
    let of_session = rises.iter().filter_map(|(session, _)| *session).collect();
    if let Some(kept) = without_outliers(of_session, |rose| *rose) {
        usual.middle.session = mark(&kept, 0.5);
        usual.mark.session = mark(&kept, BUSY_MARK);
    }
    let of_week = rises.iter().filter_map(|(_, week)| *week).collect();
    if let Some(kept) = without_outliers(of_week, |rose| *rose) {
        usual.middle.week = mark(&kept, 0.5);
        usual.mark.week = mark(&kept, BUSY_MARK);
    }
    let count = |end: End| jobs.iter().filter(|job| job.end == end).count();
    let (well, badly) = (count(End::Well), count(End::Badly));
    if well + badly >= ENOUGH {
        usual.ends_well = well as f64 / (well + badly) as f64;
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

fn work_between(rows: &Rows, a: &ReadingRow, b: &ReadingRow) -> Option<f64> {
    let overlaps = |began: f64, ended: f64| began < b.at && ended > a.at;
    let chatted = rows
        .chat
        .iter()
        .any(|chat| chat.account == a.account && overlaps(chat.began, chat.ended));
    if chatted {
        return None;
    }
    let mut work = 0.0;
    for job in rows
        .jobs
        .iter()
        .filter(|job| job.account == a.account && overlaps(job.began, job.ended))
    {
        if job.began < a.at || job.ended > b.at || job.pool != a.pool {
            return None;
        }
        work += job.work?;
    }
    (work > 0.0).then_some(work)
}

fn worth_of(
    pairs: &[(f64, &ReadingRow, &ReadingRow)],
    used: impl Fn(&ReadingRow) -> Option<f64>,
) -> Option<f64> {
    let samples: Vec<(f64, f64)> = pairs
        .iter()
        .filter_map(|(work, a, b)| {
            let rose = used(b)? - used(a)?;
            (rose > 0.0).then_some((*work, rose))
        })
        .collect();
    let kept = without_outliers(samples, |(work, rose)| work / rose)?;
    let (work, rose) = kept
        .iter()
        .fold((0.0, 0.0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
    (rose > 0.0).then(|| work / rose)
}

fn worths(rows: &Rows) -> BTreeMap<Key, (Option<f64>, Option<f64>)> {
    let mut of_seat: BTreeMap<Key, Vec<&ReadingRow>> = BTreeMap::new();
    for reading in &rows.readings {
        let key = (reading.account.clone(), reading.pool.clone());
        of_seat.entry(key).or_default().push(reading);
    }
    of_seat
        .into_iter()
        .map(|(key, mut readings)| {
            readings.sort_by(|a, b| a.at.total_cmp(&b.at));
            let pairs: Vec<(f64, &ReadingRow, &ReadingRow)> = readings
                .windows(2)
                .filter_map(|pair| {
                    let [a, b] = pair else {
                        return None;
                    };
                    Some((work_between(rows, a, b)?, *a, *b))
                })
                .collect();
            let worth = (
                worth_of(&pairs, |reading| reading.session),
                worth_of(&pairs, |reading| reading.week),
            );
            (key, worth)
        })
        .collect()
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
        .filter(|(_, jobs)| jobs.len() >= ENOUGH)
        .map(|(role, jobs)| {
            let writers: BTreeSet<Option<String>> =
                jobs.iter().map(|job| job.written_by.clone()).collect();
            let rates = writers
                .into_iter()
                .map(|writer| {
                    let of_writer = jobs
                        .iter()
                        .filter(|job| job.written_by == writer)
                        .map(|job| (job.began, 1.0));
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
    Learned {
        usual: by_model
            .into_iter()
            .map(|(key, jobs)| {
                let usual = usual_of(&key.1, &jobs, &rows);
                (key, usual)
            })
            .collect(),
        worth: worths(&rows),
        special,
        seen_enough: rows.jobs.len() >= ENOUGH && now - first >= KNOWN_AFTER,
        chat: chats
            .into_iter()
            .filter(|(_, rows)| rows.len() >= ENOUGH)
            .map(|(account, rows)| (account, rate(rows.into_iter(), first, now)))
            .collect(),
    }
}

fn can_do(seat: &Seat, kind: &Special, writer: Option<&str>, now: f64) -> Option<String> {
    let writer = writer.filter(|_| kind.by_another);
    let shut = matches!(seat.closed, Some(Closed::Off | Closed::SignedOut));
    if shut || limit(seat, now).is_some() || is_full(seat, now) {
        return None;
    }
    if !kind.needs.iter().all(|need| seat.abilities.contains(need)) {
        return None;
    }
    seat.offers
        .iter()
        .find(|offer| offer.roles.contains(&kind.role) && Some(offer.maker.as_str()) != writer)
        .map(|offer| offer.model.clone())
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

    pub fn worth(&self, account: &str, pool: &str) -> (Option<f64>, Option<f64>) {
        self.worth
            .get(&(account.to_string(), pool.to_string()))
            .copied()
            .unwrap_or_default()
    }

    pub fn job(&self, job: Job, seats: &[Seat]) -> Job {
        let mut usual: Vec<Usual> = Vec::new();
        for offer in seats.iter().flat_map(|seat| &seat.offers) {
            if !usual.iter().any(|known| known.model == offer.model) {
                usual.push(self.usual(&job.role, &offer.model));
            }
        }
        Job { usual, ..job }
    }

    pub fn fill(&self, seats: &mut [Seat], kinds: &[Special], main_maker: Option<&str>, now: f64) {
        for seat in seats.iter_mut() {
            let (session, week) = self.worth(&seat.id, &seat.pool);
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
        match self.chat.get(&seat.id).filter(|_| known) {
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
            let able = |other: &&Seat| can_do(other, kind, writer, now).is_some();
            seats.iter().filter(able).count().max(1) as f64
        };
        for kind in kinds {
            let Some(rates) = self.special.get(&kind.role) else {
                if !self.seen_enough && can_do(seat, kind, main_maker, now).is_some() {
                    share = share.max(UNKNOWN_KEPT / able(kind, main_maker));
                }
                continue;
            };
            for (writer, rate) in rates {
                let writer = writer.as_deref().or(main_maker);
                let Some(model) = can_do(seat, kind, writer, now) else {
                    continue;
                };
                let able = able(kind, writer);
                let one = self.usual(&kind.role, &model).middle.in_week();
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
