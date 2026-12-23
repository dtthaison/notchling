use notchling_engine::outbox::{State, Tool};
use notchling_engine::reply::shell;
use notchling_engine::transcript::model::Conversation;

use super::busy::Busy;
use super::outbox::{Bubble, Button, OutboxRow, Status};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub row: String,
    pub command: String,
    pub since_ms: i64,
}

fn typed(text: &str) -> Option<String> {
    if !shell::is_command(text) {
        return None;
    }
    let command = shell::normalize(text);
    Some(command.strip_prefix('!')?.trim().to_owned())
}

pub fn command(rows: &[OutboxRow], conversation: &Conversation) -> Option<Running> {
    let newest = rows
        .iter()
        .filter(|row| row.tool == Tool::Claude)
        .filter(|row| matches!(row.state, State::Sending | State::Unsure))
        .filter_map(|row| {
            Some(Running {
                row: row.id.clone(),
                command: typed(&row.text)?,
                since_ms: row.attempt_ms?,
            })
        })
        .max_by_key(|running| running.since_ms)?;
    let silent = conversation
        .items
        .iter()
        .rev()
        .find_map(|item| item.date)
        .is_none_or(|at| (at * 1000.0) as i64 <= newest.since_ms);
    silent.then_some(newest)
}

pub fn explain(bubbles: &mut [Bubble], running: Option<&Running>) {
    let Some(running) = running else {
        return;
    };
    for bubble in bubbles {
        if bubble.id == running.row {
            bubble.status = Status::Busy(Busy::Running {
                since_ms: running.since_ms,
            });
            bubble.buttons = vec![Button::StopCommand];
            continue;
        }
        let waits = matches!(
            bubble.status,
            Status::Queued | Status::WaitsForTurn | Status::WaitsForPrevious | Status::Busy(_)
        );
        if !waits {
            continue;
        }
        let same = typed(&bubble.text).is_some_and(|text| text == running.command);
        bubble.status = Status::Busy(match same {
            true => Busy::SameCommand,
            false => Busy::Command,
        });
    }
}

#[cfg(test)]
#[path = "running_tests.rs"]
mod tests;
