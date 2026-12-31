use super::*;
use crate::delegate::addresses::Keys;
use crate::delegate::choice::learn::{learn, End, JobRow, Learned, ReadingRow, Rows};
use crate::delegate::record::{self, Delegation, PlanTime, PlanUse, STALE_AFTER_SECS};
use crate::delegate::{claude_log, record_cache, target};
use std::collections::HashMap;

const CODE: &str = "code";
const READ: &str = "read";

pub(super) fn learned(deps: &Deps, reviewers: &[String], keys: &Keys, now: f64) -> Learned {
    let Some(file) = deps.catalog_file.as_ref() else {
        return Learned::default();
    };
    let jobs = record_cache::read_now(&file.with_file_name(record::FOLDER)).list;
    let costs: HashMap<String, f64> = claude_log::load(&file.with_file_name(claude_log::FILE_NAME))
        .into_iter()
        .filter_map(|entry| Some((entry.session?, entry.cost_usd?)))
        .collect();
    learn(&rows_of(&jobs, &costs, reviewers, (keys, now)), now)
}

fn end_of(job: &Delegation) -> Option<End> {
    let ended = job.outcome?;
    Some(match ended {
        record::End::Ok => End::Well,
        record::End::Stopped => End::Stopped,
        record::End::Failed if !job.tried_accounts.is_empty() || job.retried_on.is_some() => {
            End::Limit
        }
        record::End::Failed => End::Badly,
    })
}

fn row_of(job: &Delegation, costs: &HashMap<String, f64>, reviewers: &[String]) -> JobRow {
    let named = job.model.clone().filter(|_| !job.image);
    let known = job.image || named.is_some();
    let model = named.unwrap_or_default();
    let reviewed = !job.image && !job.write && reviewers.contains(&model);
    let role = match reviewed {
        true => REVIEW,
        false if job.image => IMAGE,
        false if job.write => CODE,
        false => READ,
    };
    let end = end_of(job).filter(|_| known && job.ended.is_some());
    JobRow {
        began: job.began(),
        ended: job.began(),
        role: role.to_string(),
        special: reviewed || job.image,
        maker: target::maker_of(&model).unwrap_or(&job.tool).to_string(),
        model,
        account: String::new(),
        pool: String::new(),
        written_by: None,
        work: job
            .session
            .as_ref()
            .and_then(|session| costs.get(session))
            .copied(),
        part: if end.is_some() { 1.0 } else { 0.0 },
        beside_chat: false,
        end: end.unwrap_or(End::Stopped),
    }
}

fn times_of(job: &Delegation, now: f64) -> Vec<PlanTime> {
    let began = job.on_plan_since();
    let read = job.use_at_start.as_ref().map(|seen| seen.account.clone());
    let last = PlanTime {
        account: read.or_else(|| job.account.clone()).unwrap_or_default(),
        began,
        ended: job.ended.unwrap_or(now.min(began + STALE_AFTER_SECS)),
        start: job.use_at_start.clone(),
        end: job.use_at_end.clone(),
    };
    job.earlier_plans.iter().cloned().chain([last]).collect()
}

fn on_plan(whole: &JobRow, time: &PlanTime, all: f64, account: String) -> JobRow {
    let part = match time.began < whole.began {
        true => 0.0,
        false if all > 0.0 => whole.part * (time.ended - time.began) / all,
        false => whole.part,
    };
    let read = time.start.as_ref().map(|seen| seen.pool.clone());
    let chat = |seen: &Option<PlanUse>| seen.as_ref().is_some_and(|seen| seen.chat);
    JobRow {
        beside_chat: chat(&time.start) || chat(&time.end),
        began: time.began,
        ended: time.ended,
        account,
        pool: read.unwrap_or_default(),
        work: whole.work.map(|work| work * part).filter(|_| part > 0.0),
        end: if part > 0.0 { whole.end } else { End::Stopped },
        part,
        ..whole.clone()
    }
}

fn readings_of(time: &PlanTime, key: &dyn Fn(&str) -> String) -> Option<[ReadingRow; 2]> {
    let (start, end) = (time.start.as_ref()?, time.end.as_ref()?);
    let same = (key(&start.account), &start.pool) == (key(&end.account), &end.pool);
    if !same || start.chat || end.chat {
        return None;
    }
    let row = |at: f64, seen: &PlanUse| ReadingRow {
        at,
        account: key(&seen.account),
        pool: seen.pool.clone(),
        session: seen.session,
        week: seen.week,
        session_resets_at: seen.session_resets_at,
        week_resets_at: seen.week_resets_at,
    };
    Some([row(time.began, start), row(time.ended, end)])
}

pub(super) fn rows_of(
    jobs: &[Delegation],
    costs: &HashMap<String, f64>,
    reviewers: &[String],
    (keys, now): (&Keys, f64),
) -> Rows {
    let mut rows = Rows::default();
    for job in jobs {
        let whole = row_of(job, costs, reviewers);
        let key = |name: &str| keys.of_account(&job.tool, name);
        let times = times_of(job, now);
        let own = times.iter().filter(|time| time.began >= whole.began);
        let all: f64 = own.map(|time| time.ended - time.began).sum();
        for time in &times {
            let account = key(&time.account);
            rows.jobs.push(on_plan(&whole, time, all, account));
            rows.readings
                .extend(readings_of(time, &key).into_iter().flatten());
        }
    }
    rows
}
