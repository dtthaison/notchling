use super::{run, Run};

pub const RUNS: &[Run] = &[
    run("dispatch", crate::jobs_cli::dispatch),
    run("jobs", crate::jobs_cli::jobs),
    run("job", crate::jobs_cli::job),
];
