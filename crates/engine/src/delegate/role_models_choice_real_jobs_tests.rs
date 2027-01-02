use super::plans::median;
use super::*;
use crate::delegate::choice::replay::{Due, STEP};
use crate::delegate::quota::FULL_AT;
use crate::words::delegate::seat_full;
use std::collections::{BTreeMap, BTreeSet};

const AGAIN_WITHIN: f64 = DAY;

type WorkAndTime = (Option<f64>, Option<f64>);

pub(super) struct Records<'a> {
    pub jobs: &'a [Delegation],
    pub costs: &'a HashMap<String, f64>,
    pub reviewers: &'a [String],
    pub keys: &'a Keys,
    pub now: f64,
}

impl Records<'_> {
    pub fn rows(&self, job: &Delegation) -> Rows {
        let job = std::slice::from_ref(job);
        log::rows_of(job, self.costs, self.reviewers, (self.keys, self.now))
    }
}

pub(super) struct World<'a> {
    pub offers: &'a [(Tool, Vec<Offer>)],
    pub main_maker: Option<&'a str>,
    pub spent: &'a HashMap<String, f64>,
    pub payer: &'a dyn Fn(&Delegation, f64) -> String,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stay {
    pub account: String,
    pub began: f64,
    pub ended: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Asked {
    pub due: Due,
    pub tool: Tool,
    pub model: String,
    pub maker: String,
    pub account: String,
    pub stays: Vec<Stay>,
    pub limits: u32,
    pub refused: bool,
    pub well: bool,
    pub known: bool,
    pub writer: bool,
}

pub(super) type ByTool = BTreeMap<&'static str, usize>;

#[derive(Debug, Default, PartialEq)]
pub(super) struct Unnamed {
    pub tools: ByTool,
    pub refused: usize,
    pub elsewhere: usize,
    pub in_use: usize,
    pub unplaced: usize,
    pub work: f64,
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Left {
    pub without_plan: usize,
    pub refused: usize,
    pub elsewhere: usize,
    pub again: usize,
    pub again_work: f64,
    pub unsaid: usize,
    pub unnamed: Unnamed,
}

pub(super) struct Past<'a> {
    records: &'a Records<'a>,
    whole: Vec<Rows>,
}

fn as_of(job: &Delegation, cutoff: f64) -> Delegation {
    let mut job = job.clone();
    let next = job.earlier_plans.iter().position(|on| on.ended > cutoff);
    if let Some(next) = next {
        let on = job.earlier_plans[next].clone();
        job.earlier_plans.truncate(next);
        (job.account, job.use_at_start) = (Some(on.account), on.start);
    }
    (job.ended, job.outcome, job.use_at_end) = (Some(cutoff), None, None);
    job
}

impl<'a> Past<'a> {
    pub fn of(records: &'a Records<'a>) -> Past<'a> {
        let whole = records.jobs.iter().map(|job| records.rows(job)).collect();
        Past { records, whole }
    }

    pub fn before(&self, cutoff: f64) -> Rows {
        let mut rows = Rows::default();
        for (job, whole) in self.records.jobs.iter().zip(&self.whole) {
            if job.began() > cutoff {
                continue;
            }
            let moved = job.earlier_plans.iter().any(|on| on.ended > cutoff);
            let own = match moved || job.ended.is_some_and(|ended| ended > cutoff) {
                true => self.records.rows(&as_of(job, cutoff)),
                false => whole.clone(),
            };
            rows.jobs.extend(own.jobs);
            rows.readings.extend(own.readings);
        }
        for job in &mut rows.jobs {
            job.ended = job.ended.min(cutoff);
        }
        rows.readings.retain(|read| read.at <= cutoff);
        rows
    }
}

fn is_again(last: &Delegation, next: &Delegation) -> bool {
    let over = match last.ended {
        Some(ended) => ended <= next.started,
        None => !record::pid_alive(last.pid),
    };
    let soon = next.started - last.ended.unwrap_or(last.began()) <= AGAIN_WITHIN;
    over && soon && last.outcome != Some(record::End::Ok)
}

fn chains(jobs: &[Delegation]) -> Vec<Vec<&Delegation>> {
    let mut order: Vec<&Delegation> = jobs.iter().collect();
    order.sort_by(|a, b| a.started.total_cmp(&b.started));
    let mut chains: Vec<Vec<&Delegation>> = Vec::new();
    let mut newest = HashMap::new();
    for job in order {
        let text = (&job.parent_session, &job.folder, &job.description);
        let same = (text, job.write, job.image);
        let open = newest.get(&same).copied();
        match open.filter(|at: &usize| chains[*at].last().is_some_and(|last| is_again(last, job))) {
            Some(at) => chains[at].push(job),
            None => {
                newest.insert(same, chains.len());
                chains.push(vec![job]);
            }
        }
    }
    chains
}

fn takes(job: &Delegation, now: f64) -> Option<f64> {
    job.ended?;
    let times = log::times_of(job, now);
    let all: f64 = times.iter().map(|on| (on.ended - on.began).max(0.0)).sum();
    (all > 0.0).then_some(all)
}

fn refused(job: &Delegation) -> bool {
    job.outcome == Some(record::End::Failed)
        && job.attempt_accounts.is_empty()
        && !job.timed_out
        && job.quiet_secs.is_none()
        && (job.session.is_none() || !job.tried_accounts.is_empty())
}

fn never_started(job: &Delegation) -> bool {
    refused(job) && job.session.is_none()
}

fn limits(job: &Delegation) -> u32 {
    if refused(job) {
        return 0;
    }
    let ran_on: BTreeSet<&String> = job.attempt_accounts.iter().collect();
    let full = |account: &&String| job.skipped_accounts.contains(&seat_full(account));
    let said = ran_on.into_iter().filter(full).count() as u32;
    let read = job.use_at_end.as_ref().is_some_and(|seen| {
        let windows = [seen.session, seen.week];
        windows.into_iter().flatten().any(|used| used >= FULL_AT)
    });
    said.max(u32::from(read && job.outcome == Some(record::End::Failed)))
}

fn unsaid(job: &Delegation, tool: Tool) -> bool {
    job.outcome == Some(record::End::Failed)
        && !target::of(tool).uses_seats()
        && !(refused(job) || job.timed_out)
        && job.use_at_end.is_none()
}

fn stays(job: &Delegation, records: &Records<'_>, world: &World<'_>) -> (Vec<Stay>, bool) {
    let times = log::times_of(job, records.now);
    let key = |time: &record::PlanTime| records.keys.of_account(&job.tool, &time.account);
    let named = times.last().is_some_and(|time| !key(time).is_empty());
    let all = times.iter().map(|time| {
        let own = key(time);
        Stay {
            account: match own.is_empty() {
                true => (world.payer)(job, time.began),
                false => own,
            },
            began: time.began,
            ended: time.ended,
        }
    });
    let placed = all.filter(|stay| !stay.account.is_empty()).collect();
    (placed, named)
}

pub(super) fn work_of(asked: &[Asked]) -> Vec<Spent> {
    let mut all = Vec::new();
    for one in asked {
        let lasts = |stay: &Stay| (stay.ended - stay.began).max(0.0);
        let whole: f64 = one.stays.iter().map(lasts).sum();
        for stay in &one.stays {
            let share = match whole > 0.0 {
                true => lasts(stay) / whole,
                false => 1.0 / one.stays.len() as f64,
            };
            let pieces = (lasts(stay) / STEP).ceil().max(1.0);
            all.extend((0..pieces as usize).map(|piece| Spent {
                tool: one.tool,
                account: stay.account.clone(),
                model: one.model.clone(),
                at: stay.began + (piece as f64 + 0.5) * lasts(stay) / pieces,
                work: one.due.work * share / pieces,
                chat: false,
            }));
        }
    }
    all
}

fn writer(job: &Delegation, jobs: &[Delegation], world: &World<'_>) -> Option<(String, String)> {
    let folder = job.folder.as_ref().filter(|folder| !folder.is_empty())?;
    let wrote = jobs
        .iter()
        .filter(|one| one.wrote() && one.folder.as_ref() == Some(folder))
        .filter(|one| one.ended.is_some_and(|ended| ended <= job.began()))
        .max_by(|a, b| {
            let ended = |one: &Delegation| one.ended.unwrap_or_default();
            ended(a).total_cmp(&ended(b))
        })?;
    let model = wrote
        .writer_models()
        .next()
        .filter(|_| !wrote.writer_unknown())?;
    let alike = world
        .offers
        .iter()
        .flat_map(|(_, offers)| offers)
        .find(|offer| claude_reviews::wrote(model, &offer.model));
    let maker = target::maker_of(model).unwrap_or(&wrote.tool);
    let model = alike.map_or(model, |offer| &offer.model);
    Some((maker.to_string(), model.to_string()))
}

fn usual<T: Copy>(
    known: &[(String, T)],
    role: &str,
    value: impl Fn(T) -> Option<f64>,
) -> Option<f64> {
    let of = |wanted: Option<&str>| {
        let own = known
            .iter()
            .filter(|(role, _)| wanted.is_none_or(|own| own == role));
        median(own.filter_map(|(_, one)| value(*one)).collect())
    };
    of(Some(role)).or_else(|| of(None))
}

pub(super) fn asked(
    records: &Records<'_>,
    world: &World<'_>,
    (from, to): (f64, f64),
) -> (Vec<Asked>, Left) {
    let whole: Vec<Rows> = records.jobs.iter().map(|job| records.rows(job)).collect();
    let learned = learn(
        &Rows {
            jobs: whole.iter().flat_map(|rows| rows.jobs.clone()).collect(),
            ..Rows::default()
        },
        records.now,
    );
    let work = |job: &Delegation| {
        let known = world.spent.get(job.session.as_ref()?).copied();
        known.filter(|work| *work > 0.0)
    };
    let known: Vec<(String, WorkAndTime)> = records
        .jobs
        .iter()
        .zip(&whole)
        .filter_map(|(job, rows)| {
            let role = rows.jobs.last()?.role.clone();
            Some((role, (work(job), takes(job, records.now))))
        })
        .collect();
    let (mut asked, mut left) = (Vec::new(), Left::default());
    for chain in chains(records.jobs) {
        let started = chain.iter().filter(|job| !never_started(job));
        let ran: Vec<&Delegation> = started.copied().collect();
        let (Some(first), Some(last)) = (chain.first(), ran.last().or(chain.last())) else {
            continue;
        };
        let at = match first.started >= from {
            true => first.started,
            false => last.began(),
        };
        if !(from..to).contains(&at) {
            continue;
        }
        let Some(tool) = Tool::from_name(&last.tool) else {
            left.without_plan += 1;
            continue;
        };
        let (stays, named) = stays(last, records, world);
        let unnamed = usize::from(!named);
        if !named {
            *left.unnamed.tools.entry(tool.raw()).or_default() += 1;
        }
        if ran.is_empty() {
            left.refused += 1;
            left.unnamed.refused += unnamed;
            continue;
        }
        if last.machine.is_some() {
            left.elsewhere += 1;
            left.unnamed.elsewhere += unnamed;
            continue;
        }
        let Some(stay) = stays.last() else {
            left.unnamed.unplaced += 1;
            left.unnamed.work += work(last).unwrap_or_default();
            continue;
        };
        let account = stay.account.clone();
        left.unnamed.in_use += unnamed;
        left.unsaid += ran.iter().filter(|job| unsaid(job, tool)).count();
        let earlier = &ran[..ran.len() - 1];
        left.again += earlier.len();
        left.again_work += earlier.iter().filter_map(|job| work(job)).sum::<f64>();
        let rows = records.rows(last);
        let Some(row) = rows.jobs.last() else {
            continue;
        };
        let own = work(last);
        let role = row.role.as_str();
        let learned_work = || learned.usual(role, &row.model).middle.work;
        let reviewed = is_review(role);
        let wrote = writer(last, records.jobs, world).filter(|_| reviewed);
        let maker = || world.main_maker.filter(|_| reviewed).map(str::to_string);
        asked.push(Asked {
            due: Due {
                at,
                role: role.to_string(),
                needs: needs_of(role),
                special: row.special,
                urgent: false,
                maker: wrote
                    .as_ref()
                    .map(|(maker, _)| maker.clone())
                    .or_else(maker),
                author: wrote.as_ref().map(|(_, model)| model.clone()),
                takes: takes(last, records.now)
                    .or_else(|| usual(&known, role, |(_, takes)| takes))
                    .unwrap_or(STEP),
                work: own
                    .or_else(learned_work)
                    .or_else(|| usual(&known, role, |(work, _)| work))
                    .unwrap_or(1.0),
            },
            tool,
            model: row.model.clone(),
            maker: row.maker.clone(),
            account,
            stays,
            limits: ran.iter().map(|job| limits(job)).sum(),
            refused: refused(first),
            well: last.outcome == Some(record::End::Ok),
            known: own.is_some(),
            writer: wrote.is_some(),
        });
    }
    asked.sort_by(|a, b| a.due.at.total_cmp(&b.due.at));
    (asked, left)
}
