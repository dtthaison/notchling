use notchling_engine::outbox::State;
use notchling_engine::reply::shell;
use notchling_engine::transcript::model::{Conversation, ItemKind};

use super::busy::Busy;
use super::outbox::{Bubble, Button, OutboxRow, Status};

const STOPPED: &str = "stop.circle";
const LONGEST_MS: i64 = 130_000;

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

fn turn_over(conversation: &Conversation) -> bool {
    for item in conversation.items.iter().rev() {
        match &item.kind {
            ItemKind::Notice { symbol, .. } if symbol == STOPPED => return true,
            ItemKind::Notice { .. } => {}
            ItemKind::TurnEnd { .. } | ItemKind::CommandOutput { .. } => return true,
            ItemKind::User { text, .. } => return text.starts_with("! ") || text == "/clear",
            _ => return false,
        }
    }
    true
}

fn told(rows: &[OutboxRow]) -> Option<Running> {
    let row = rows.iter().find(|row| row.state == State::InQueue)?;
    Some(Running {
        row: row.id.clone(),
        command: typed(&row.text)?,
        since_ms: row.attempt_ms?,
    })
}

pub fn command(
    rows: &[OutboxRow],
    conversation: &Conversation,
    at_prompt: bool,
    now_ms: i64,
) -> Option<Running> {
    if !turn_over(conversation) {
        return None;
    }
    if let Some(running) = told(rows) {
        return Some(running);
    }
    let last_ms = conversation
        .items
        .iter()
        .rev()
        .find_map(|item| item.date)
        .map_or(i64::MIN, |at| (at * 1000.0) as i64);
    let sent: Vec<Running> = rows
        .iter()
        .filter(|row| matches!(row.state, State::Sending | State::Unsure))
        .filter_map(|row| {
            Some(Running {
                row: row.id.clone(),
                command: typed(&row.text)?,
                since_ms: row.attempt_ms.filter(|at| *at >= last_ms)?,
            })
        })
        .collect();
    let first = |all: Vec<Running>| all.into_iter().min_by_key(|running| running.since_ms);
    let (fresh, old): (Vec<Running>, Vec<Running>) = sent
        .into_iter()
        .partition(|running| now_ms - running.since_ms < LONGEST_MS);
    first(fresh).or_else(|| first(old).filter(|_| !at_prompt))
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
