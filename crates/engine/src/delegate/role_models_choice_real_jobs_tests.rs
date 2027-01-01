use super::plans::median;
use super::*;
use crate::delegate::choice::replay::{Due, STEP};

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
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Asked {
    pub due: Due,
    pub tool: Tool,
    pub maker: String,
    pub account: String,
    pub limits: u32,
    pub well: bool,
    pub known: bool,
    pub writer: bool,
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
            let own = match job.ended.is_some_and(|ended| ended > cutoff) {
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

fn limits(job: &Delegation, rows: &Rows) -> u32 {
    let hit = rows.jobs.last().is_some_and(|row| row.end == End::Limit);
    (job.tried_accounts.len() as u32).max(u32::from(hit))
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
) -> (Vec<Asked>, usize) {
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
    let (mut asked, mut without_plan) = (Vec::new(), 0);
    for chain in chains(records.jobs) {
        let (Some(first), Some(last)) = (chain.first(), chain.last()) else {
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
            without_plan += 1;
            continue;
        };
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
            maker: row.maker.clone(),
            account: row.account.clone(),
            limits: chain
                .iter()
                .map(|job| limits(job, &records.rows(job)))
                .sum(),
            well: last.outcome == Some(record::End::Ok),
            known: own.is_some(),
            writer: wrote.is_some(),
        });
    }
    asked.sort_by(|a, b| a.due.at.total_cmp(&b.due.at));
    (asked, without_plan)
}
