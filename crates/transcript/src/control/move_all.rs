use super::plan::{Outcome, Plan, Step};
use super::session::{conversation_of, flags_for_job, resume_plan_step, stop_for};
use crate::sessions::fresh::Process;
use crate::sessions::{config_dir_for_job, lane_jobs, Agent, AgentTarget, Lane, Roots};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveJob {
    pub agent_id: String,
    pub job_id: String,
    pub name: String,
    pub cwd: String,
    pub transcript: String,
    pub lane: String,
    pub closing: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoveAllPlan {
    pub jobs: Vec<MoveJob>,
    pub close_lane: Option<String>,
    pub switch_main: Option<String>,
    pub signed_out: Vec<String>,
}

impl MoveAllPlan {
    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty() && self.close_lane.is_none() && self.switch_main.is_none()
    }

    pub fn job_ids(&self) -> Vec<String> {
        self.jobs.iter().map(|job| job.job_id.clone()).collect()
    }

    pub fn left_behind(
        &self,
        agents: &[Agent],
        lanes: &[Lane],
        main_dir: &Path,
        process: &dyn Fn(u32) -> Process,
    ) -> std::io::Result<Vec<String>> {
        let closing = self
            .close_lane
            .as_deref()
            .and_then(|name| lanes.iter().find(|l| l.name == name));
        let Some(lane) = closing else {
            return Ok(Vec::new());
        };
        let mut others: Vec<PathBuf> = lanes.iter().map(|l| PathBuf::from(&l.path)).collect();
        others.push(main_dir.to_path_buf());
        Ok(lane_jobs(&lane.path, &others, process)?
            .iter()
            .filter(|job| job.going && !self.jobs.iter().any(|j| j.job_id == job.id))
            .map(|job| {
                agents
                    .iter()
                    .find(|a| matches!(&a.target, AgentTarget::Job(id) if *id == job.id))
                    .map_or_else(|| job.name().to_string(), |a| a.name.clone())
            })
            .collect())
    }

    pub fn make(
        agents: &[Agent],
        lanes: &[Lane],
        active_id: Option<&str>,
        target: Option<&str>,
    ) -> MoveAllPlan {
        let target = if target == active_id { None } else { target };
        let lane_paths: HashSet<&str> = lanes.iter().map(|l| l.path.as_str()).collect();
        let closing = target.and_then(|id| lanes.iter().find(|l| l.account_id == id));
        let mut plan = MoveAllPlan {
            switch_main: target.map(String::from),
            close_lane: closing.map(|l| l.name.clone()),
            ..MoveAllPlan::default()
        };
        for agent in agents {
            let Some(dir) = agent.config_dir.as_deref() else {
                continue;
            };
            if !lane_paths.contains(dir) {
                continue;
            }
            match &agent.target {
                AgentTarget::Job(job_id) => {
                    let Some(transcript) = agent.transcript_path.as_deref() else {
                        continue;
                    };
                    if agent.label == "Stopped" || agent.rests() {
                        continue;
                    }
                    plan.jobs.push(MoveJob {
                        agent_id: agent.id.clone(),
                        job_id: job_id.clone(),
                        name: agent.name.clone(),
                        cwd: agent.cwd.clone(),
                        transcript: transcript.to_string(),
                        lane: dir.to_string(),
                        closing: closing.is_some_and(|l| l.path == dir),
                    });
                }
                AgentTarget::Process(_) => {
                    if closing.is_some_and(|l| l.path == dir) {
                        plan.signed_out.push(agent.name.clone());
                    }
                }
                AgentTarget::Resume { .. } => {}
            }
        }
        plan
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobMove {
    pub agent_id: String,
    pub job_id: String,
    pub conversation: String,
    pub closing: bool,
    pub stop: Plan,
    pub resume: Plan,
    pub back: Plan,
}

pub fn plan_move_all_jobs(plan: &MoveAllPlan, roots: &Roots) -> Vec<JobMove> {
    plan.jobs
        .iter()
        .map(|job| {
            let flags = flags_for_job(roots, &job.job_id, &job.name);
            let conversation = conversation_of(&job.transcript).unwrap_or_default();
            let resume_in = |dir: Option<&str>| Plan {
                steps: vec![Step::Run(resume_plan_step(
                    roots,
                    &job.job_id,
                    &conversation,
                    &job.cwd,
                    dir,
                    &flags,
                ))],
                outcome: Outcome::NewJob,
            };
            JobMove {
                agent_id: job.agent_id.clone(),
                job_id: job.job_id.clone(),
                closing: job.closing,
                stop: stop_for(
                    &job.job_id,
                    config_dir_for_job(roots, &job.job_id).as_deref(),
                ),
                resume: resume_in(None),
                back: resume_in(Some(&job.lane)),
                conversation,
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "move_all_tests.rs"]
mod tests;
