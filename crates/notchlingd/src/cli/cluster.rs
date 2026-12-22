use super::{run, Run};

pub const RUNS: &[Run] = &[run("cluster", |args| {
    match args.first().map(String::as_str) {
        Some(word) if crate::cluster_admin_cli::handles(word) => {
            crate::cluster_admin_cli::run(args)
        }
        _ => crate::cluster_cli::run(args),
    }
})];
