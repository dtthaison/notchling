use super::{run, Run};

pub const RUNS: &[Run] = &[
    run("cost", crate::cost_setup_cli::dispatch),
    run("install", crate::install_cli::run),
    run("check-updates", |args| {
        crate::versions_cli::check_updates(args)
    }),
    run("update", crate::update_cli::run),
    run("whats-new", |args| {
        crate::whats_new_cli::run(args, &mut std::io::stdout())
    }),
];
