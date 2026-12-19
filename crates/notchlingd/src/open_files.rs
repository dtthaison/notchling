use crate::log_checks::Warnings;
use notchling_local_api::descriptors;
use notchling_local_api::OpenFiles;
use notchling_locale as t;
use std::time::Duration;

pub const WARNING_ID: &str = "open-files";
pub const CHECK_EVERY: Duration = Duration::from_secs(30);
const CALM_PERCENT: u64 = 60;

pub fn raise_limit() -> Option<(u64, u64)> {
    descriptors::raise_soft_limit(descriptors::WANTED)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Warn(OpenFiles),
    Calm,
    Nothing,
}

#[derive(Default)]
pub struct Gauge {
    warned: bool,
}

impl Gauge {
    pub fn step(&mut self, files: Option<OpenFiles>) -> Step {
        let Some(files) = files else {
            return Step::Nothing;
        };
        if !self.warned && descriptors::past_warning(&files) {
            self.warned = true;
            return Step::Warn(files);
        }
        if self.warned && files.open.saturating_mul(100) < files.limit.saturating_mul(CALM_PERCENT)
        {
            self.warned = false;
            return Step::Calm;
        }
        Step::Nothing
    }

    pub fn check(&mut self, files: Option<OpenFiles>, warnings: &dyn Warnings) {
        match self.step(files) {
            Step::Warn(files) => warnings.raise(
                WARNING_ID,
                t::inbox::open_files_title(),
                &t::inbox::open_files_detail(&files.open.to_string(), &files.limit.to_string()),
            ),
            Step::Calm => warnings.resolve(WARNING_ID),
            Step::Nothing => {}
        }
    }
}

#[cfg(test)]
#[path = "open_files_tests.rs"]
mod tests;
