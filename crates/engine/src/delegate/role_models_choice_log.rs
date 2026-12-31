use super::*;
use crate::delegate::choice::learn::{learn, End, JobRow, Learned, ReadingRow, Rows};
use crate::delegate::record::{self, Delegation, PlanUse};
use crate::delegate::{claude_log, record_cache, target};
use std::collections::HashMap;

const CODE: &str = "code";
const READ: &str = "read";

pub(super) fn learned(deps: &Deps, reviewers: &[String], now: f64) -> Learned {
    let Some(file) = deps.catalog_file.as_ref() else {
        return Learned::default();
    };
    let jobs = record_cache::read_now(&file.with_file_name(record::FOLDER)).list;
    let costs: HashMap<String, f64> = claude_log::load(&file.with_file_name(claude_log::FILE_NAME))
        .into_iter()
        .filter_map(|entry| Some((entry.session?, entry.cost_usd?)))
        .collect();
    learn(&rows_of(&jobs, &costs, reviewers), now)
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

fn row_of(job: &Delegation, costs: &HashMap<String, f64>, reviewers: &[String]) -> Option<JobRow> {
    let model = match job.image {
        true => String::new(),
        false => job.model.clone()?,
    };
    let reviewed = !job.image && !job.write && reviewers.contains(&model);
    let role = match reviewed {
        true => REVIEW,
        false if job.image => IMAGE,
        false if job.write => CODE,
        false => READ,
    };
    let seat = readings_of(job).map(|[start, _]| (start.account, start.pool));
    let (account, pool) =
        seat.unwrap_or_else(|| (job.account.clone().unwrap_or_default(), String::new()));
    Some(JobRow {
        began: job.began(),
        ended: job.ended?,
        role: role.to_string(),
        special: reviewed || job.image,
        maker: target::maker_of(&model).unwrap_or(&job.tool).to_string(),
        model,
        account,
        pool,
        written_by: None,
        work: job
            .session
            .as_ref()
            .and_then(|session| costs.get(session))
            .copied(),
        end: end_of(job)?,
    })
}

fn readings_of(job: &Delegation) -> Option<[ReadingRow; 2]> {
    let (start, end) = (job.use_at_start.as_ref()?, job.use_at_end.as_ref()?);
    let same = (&start.account, &start.pool) == (&end.account, &end.pool);
    if !same || start.chat || end.chat {
        return None;
    }
    let row = |at: f64, seen: &PlanUse| ReadingRow {
        at,
        account: seen.account.clone(),
        pool: seen.pool.clone(),
        session: seen.session,
        week: seen.week,
    };
    Some([row(job.began(), start), row(job.ended?, end)])
}

pub(super) fn rows_of(
    jobs: &[Delegation],
    costs: &HashMap<String, f64>,
    reviewers: &[String],
) -> Rows {
    Rows {
        jobs: jobs
            .iter()
            .filter_map(|job| row_of(job, costs, reviewers))
            .collect(),
        readings: jobs.iter().filter_map(readings_of).flatten().collect(),
        ..Rows::default()
    }
}
