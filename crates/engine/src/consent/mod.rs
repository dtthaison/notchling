mod alerts;
mod inbox_item;
pub mod kinds;
mod model;
pub mod retry;
pub mod rules;
mod say_grants;
mod store;
mod worker_switch;

pub use alerts::alert_actions;
pub use inbox_item::{consent_of, detail_of, item, item_id, title_of, DETAIL_CHARS, TITLE_CHARS};
pub use kinds::{
    daemon_only, phone_may_allow, spec, BotChangeAction, BotGrantChange, BotModelPick, BotPowers,
    KindSpec, Opener, Outcome, ACCOUNT, AGENT_MCP, AUTONOMY, BOT_CHANGE, CHECKS_APPROVE,
    CLAUDE_MCP, CLUSTER, COST_PROFILE, DELIVERY_TRAIN, DISPATCH, ENDPOINT, FILE_EDIT, GITHUB_APP,
    INSTALL, JOB, JOB_STOP, KINDS, MACHINE, MODEL, OUTBOX, OUTPUT_CHANGE, PLAN, SECRET_REQUEST,
    SESSION, SESSION_STOP, SETTING, SWITCH, UPDATE, WORK_APPROVE, WORK_PRIORITY, WORK_REJECT,
    WORK_RETRY, WORK_STEER,
};
pub use kinds::{APP_UPDATE, DISK_CLEAN};
pub use model::{
    bucket_of, clean_note, clean_reason, new_id, AnswerOn, AppliedBy, Consent, New, Refusal, State,
    COOLDOWN_MS, DAEMON_BUCKET, DAEMON_PER_HOUR, DAEMON_WAITING, DEFAULT_EXPIRY_MS, HOUR_MS,
    IDEM_MS, LONG_ALL, LONG_EXPIRY_MS, LONG_PER_SESSION, MAX_EXPIRY_MS, MIN_EXPIRY_MS, NOTE_CHARS,
    OPENED_MIN_MS, OPENED_PER_HOUR, REASON_CHARS, ROOT_MAX_EXPIRY_MS, ROOT_PER_HOUR, ROOT_WAITING,
    UNVERIFIED_BUCKET, WAITING_ALL, WAITING_PER_SESSION,
};
pub use say_grants::{offers_windows, plain_message, say_window, SayGrant, SayPass, SAY_WINDOWS};
pub use store::{ConsentStore, Opened, Restart, Taken};
pub use worker_switch::{member_set_args, worker_switch, WorkerSwitch};

#[cfg(test)]
#[path = "alerts_tests.rs"]
mod alerts_tests;
#[cfg(test)]
#[path = "job_kinds_tests.rs"]
mod job_kinds_tests;
#[cfg(test)]
#[path = "p8_kinds_tests.rs"]
mod p8_kinds_tests;
#[cfg(test)]
#[path = "retry_tests.rs"]
mod retry_tests;
#[cfg(test)]
#[path = "rules_tests.rs"]
mod rules_tests;
#[cfg(test)]
#[path = "say_grants_tests.rs"]
mod say_grants_tests;
#[cfg(test)]
#[path = "store_tests.rs"]
mod store_tests;
