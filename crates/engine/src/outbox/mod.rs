mod answer;
mod command;
mod gate;
mod model;
mod outcome;
mod refusal;
mod standing;
mod store;
mod verdict;

pub const QUEUE_LINE_MS: i64 = 5_000;
pub const VERIFY_WATCH_MS: i64 = 10_000;
pub const VERIFY_LOOK_MS: i64 = 30_000;
pub const ATTACH_IDLE_MS: i64 = 10_000;
pub const TURN_SETTLE_MS: i64 = 3_000;
pub const QUEUE_STALE_MS: i64 = 10_000;
pub const GONE_AFTER_MS: i64 = 60_000;
pub const GONE_RECHECK_MS: i64 = 10_000;
pub const WAKE_AFTER_MS: i64 = 30_000;
pub const UNREADABLE_AFTER_MS: i64 = 30_000;
pub const SLOW_READ_MS: i64 = 2_000;
pub const DONE_STOPS_AFTER_TRIES: u32 = 3;
pub const WAKE_FORGIVEN_TRIES: u32 = 6;
pub const DIALOG_RECHECK_MS: i64 = 30_000;
pub const ANSWER_GRACE_MS: i64 = 3_000;
pub const ANSWER_RECHECK_MS: i64 = 5_000;
pub const ANSWER_CLOSED_READS: u32 = 3;
pub const ANSWER_HOLD_MS: i64 = 600_000;
pub const LOGIN_RECHECK_MS: i64 = 5_000;
pub const TRUST_RECHECK_MS: i64 = 5_000;
pub const REPLY_WAIT_MS: i64 = 50_000;
pub const POSTMEN_MAX: usize = 32;
pub const UNSURE_HOLD_MS: i64 = 120_000;
pub const NOT_SENT_RETRIES: u32 = 3;
pub const HOLD_LEASE_MS: i64 = 600_000;
pub const CLAIM_WAIT: std::time::Duration = std::time::Duration::from_secs(15);
pub const UNFOLLOWED: &str = "unfollowed";

pub use answer::{AnswerWatch, Seen};
pub use command::{holds_command, typed_command, BOX_SHOWN_MAX};
pub use gate::{gate, idle_at_prompt, may_run, recount, waits_for_idle, Facts, Gate, Job};
pub use model::{
    new_id, Anchor, Change, Earlier, InsertError, Kind, New, Row, State, Tool, Via, Why, MAX_ROWS,
    MAX_TEXT,
};
pub use outcome::{after, backoff_ms, forgiven, After, Tried, TryEnd};
pub use refusal::{
    is_settled, BEING_SENT, BUSY, CHANGED, DELIVERED, IN_QUEUE, NO_MESSAGE, STARTED_REASON,
};
pub use standing::{standing, Standing};
pub use store::{OutboxStore, StopBefore, StopBy, StopRecord};
pub use verdict::{line_within, queued_verdict, verdict, Listed, QueuedVerdict, Verdict};

#[cfg(test)]
#[path = "answer_tests.rs"]
mod answer_tests;
#[cfg(test)]
#[path = "command_tests.rs"]
mod command_tests;
#[cfg(test)]
#[path = "gate_answer_tests.rs"]
mod gate_answer_tests;
#[cfg(test)]
#[path = "gate_idle_tests.rs"]
mod gate_idle_tests;
#[cfg(test)]
#[path = "gate_tests.rs"]
mod gate_tests;
#[cfg(test)]
#[path = "model_tests.rs"]
mod model_tests;
#[cfg(test)]
#[path = "outcome_tests.rs"]
mod outcome_tests;
#[cfg(test)]
#[path = "refusal_tests.rs"]
mod refusal_tests;
#[cfg(test)]
#[path = "store_anchor_tests.rs"]
mod store_anchor_tests;
#[cfg(test)]
#[path = "store_aside_tests.rs"]
mod store_aside_tests;
#[cfg(test)]
#[path = "store_blank_tests.rs"]
mod store_blank_tests;
#[cfg(test)]
#[path = "store_done_tests.rs"]
mod store_done_tests;
#[cfg(test)]
#[path = "store_earlier_tests.rs"]
mod store_earlier_tests;
#[cfg(test)]
#[path = "store_join_tests.rs"]
mod store_join_tests;
#[cfg(test)]
#[path = "store_shown_tests.rs"]
mod store_shown_tests;
#[cfg(test)]
#[path = "store_take_tests.rs"]
mod store_take_tests;
#[cfg(test)]
#[path = "store_tests.rs"]
mod store_tests;
#[cfg(test)]
#[path = "store_unsent_tests.rs"]
mod store_unsent_tests;
#[cfg(test)]
#[path = "store_unsure_queue_tests.rs"]
mod store_unsure_queue_tests;
#[cfg(test)]
#[path = "store_unsure_tests.rs"]
mod store_unsure_tests;
#[cfg(test)]
#[path = "verdict_tests.rs"]
mod verdict_tests;
#[cfg(test)]
#[path = "wake_tests.rs"]
mod wake_tests;
