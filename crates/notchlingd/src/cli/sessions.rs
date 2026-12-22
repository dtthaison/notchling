use super::{run, Run};

pub const RUNS: &[Run] = &[
    run("session", |args| match args.first().map(String::as_str) {
        Some("reload") => crate::reload_cli::run(args),
        _ => crate::session_cli::run(args),
    }),
    run("shells", crate::shells_cli::run),
    run("chat", crate::chat_cli::run),
];
