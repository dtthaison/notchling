#[path = "answers.rs"]
pub mod consent_answers;
#[path = "apart.rs"]
pub mod consent_apart;
#[path = "cli.rs"]
pub mod consent_cli;
#[path = "events.rs"]
pub mod consent_events;
#[path = "failure.rs"]
pub mod consent_failure;
#[path = "keyed.rs"]
pub mod consent_keyed;
#[path = "live.rs"]
pub mod consent_live;
#[path = "ops.rs"]
pub mod consent_ops;
#[path = "parts.rs"]
pub mod consent_parts;
#[path = "reads.rs"]
pub mod consent_reads;
#[path = "retry.rs"]
pub mod consent_retry;
#[path = "say_grants.rs"]
pub mod consent_say_grants;
#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "testkit.rs"]
pub mod consent_testkit;
#[path = "wire.rs"]
pub mod consent_wire;
