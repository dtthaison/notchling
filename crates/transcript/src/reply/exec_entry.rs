use super::exec::{execute_clearing, Clearing, Failure, Outcome, Pty, QueueLog, ScreenCheck};
use super::plan::Plan;

pub fn execute(
    plan: &Plan,
    pty: &mut dyn Pty,
    check: &dyn ScreenCheck,
    log: &mut dyn QueueLog,
) -> Result<Outcome, Failure> {
    execute_noting(plan, pty, check, log, &mut Vec::new())
}

pub fn execute_noting(
    plan: &Plan,
    pty: &mut dyn Pty,
    check: &dyn ScreenCheck,
    log: &mut dyn QueueLog,
    trail: &mut Vec<String>,
) -> Result<Outcome, Failure> {
    execute_clearing(plan, pty, check, log, trail, &Clearing::default())
}
