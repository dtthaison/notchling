pub mod git;
pub mod grant_value;
pub mod kept;
pub mod lane_service;
pub mod launcher;
pub mod move_all;
pub mod network;
pub mod plan;
pub mod run;
pub mod session;
pub mod slash;
pub mod takeover;
pub mod trust;
pub mod wake;

pub use git::{plan_git_status, GitInfo};
pub use kept::Kept;
pub use lane_service::{
    end_and_wait, plan_stop_service, read_supervisor, restart_service, NoSupervisors,
    RealSupervisors, Restarted, Supervisor, Supervisors,
};
pub use launcher::{Call, FakeLauncher, LaunchError, LaunchOutput, Launcher, RealLauncher};
pub use move_all::{plan_move_all_jobs, JobMove, MoveAllPlan, MoveJob};
pub use plan::{
    Command, Expect, KeyStep, Outcome, Plan, PlanError, PtyScript, Quiet, RunStep, Step,
    CONFIG_DIR_VAR, LOGIN_TOKEN_VAR,
};
pub use run::{execute, job_id_in_launch_output, ControlError, Report};
pub use session::{
    claude_json_for, job_state_path, plan_move, plan_move_with, plan_new_session, plan_remove,
    plan_respawn, plan_resume, plan_resume_on, plan_stop, NewSession, ResumeError,
};
pub use slash::{Route, SlashCommand};
pub use takeover::{offers_takeover, prompt_for, TakeoverState};
pub use trust::plan_trust_folder;
pub use wake::{Nudge, WakeResumer};

#[cfg(test)]
mod kept_tests;
#[cfg(test)]
mod lane_service_tests;
#[cfg(test)]
mod launcher_secret_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod session_tests;
