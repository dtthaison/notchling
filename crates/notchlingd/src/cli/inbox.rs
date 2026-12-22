use super::{run, Run};
use crate::mine_cli::Read;

pub const RUNS: &[Run] = &[
    run("consent", |args| crate::consent_cli::run(args, false)),
    run("consents", |args| crate::consent_cli::run(args, true)),
    run("ask", |args| crate::ask_cli::run_ask(args, None)),
    run("asks", |args| crate::ask_cli::run_asks(args, None)),
    run("answer", |args| crate::ask_cli::run_answer(args, None)),
    run("watch", crate::watch_cli::run),
    run("outbox", |args| crate::mine_cli::run(Read::Outbox, args)),
    run("receipts", |args| {
        crate::mine_cli::run(Read::Receipts, args)
    }),
    run("activity", |args| {
        crate::mine_cli::run(Read::Activity, args)
    }),
    run("prompts", |args| crate::mine_cli::run(Read::Prompts, args)),
];
