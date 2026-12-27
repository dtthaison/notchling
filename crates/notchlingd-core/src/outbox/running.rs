use crate::outbox_anchor::message_of;
use crate::outbox_courier::JobFiles;
use notchling_engine::outbox::{may_run, typed_command, Row};
use notchling_engine::sessions::Agent;
use notchling_engine::transcript::queue_state::{queue_lists, QueueState};

pub const COMMAND_RUNS_MS: i64 = 130_000;

pub(crate) fn still_runs(
    row: &Row,
    status: impl FnOnce() -> Option<String>,
    left_queue: impl FnOnce() -> Option<i64>,
    now_ms: i64,
) -> bool {
    let within = |at: i64| (now_ms - at).abs() < COMMAND_RUNS_MS;
    typed_command(row.tool, &row.text)
        && !row.unsent
        && status().as_deref() == Some("busy")
        && row
            .attempt_ms
            .is_some_and(|typed| within(typed) || left_queue().is_some_and(within))
}

pub(crate) fn live_queue(files: &dyn JobFiles, job: &str, transcript: &str) -> Option<QueueState> {
    let queue = files.queue(transcript, None)?;
    if queue == QueueState::default() {
        return Some(queue);
    }
    match files.holder(job).queue_since() {
        Some(since) => files.queue(transcript, Some(since)),
        None => Some(queue),
    }
}

pub(crate) fn holds_retry(files: &dyn JobFiles, agent: &Agent, row: &Row, now_ms: i64) -> bool {
    let left_queue = || {
        let path = files.transcript(agent)?;
        queue_lists(&path, &message_of(row), None)?.left_ms
    };
    may_run(row) && still_runs(row, || files.status(&row.session), left_queue, now_ms)
}
