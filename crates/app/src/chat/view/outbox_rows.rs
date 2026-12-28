use std::path::PathBuf;

use gpui::{Div, Styled};
use notchling_kit::ui::icon;
use notchling_kit::{Appearance, Icon, Ink};

use notchling_engine::outbox::{
    is_settled, Tool, BEING_SENT, BUSY, CHANGED, HOLD_LEASE_MS, STARTED_REASON,
};
use notchling_engine::reply::exec::wake_open_elsewhere;
use notchling_locale as t;
use serde_json::{json, Value};

use crate::acting::Request;
use crate::actions::SendFailure;
use crate::chat::activity::work_stats;
use crate::chat::busy::Busy;
use crate::chat::outbox::{Bubble, Button, OutboxRow, Status};
use crate::tools::requests::Pick;

fn has_started(failure: &SendFailure) -> bool {
    let reason = failure.data.as_ref().and_then(|data| data.get("reason"));
    reason.and_then(|reason| reason.as_str()) == Some(STARTED_REASON)
}

pub fn may_have_gone_in(failure: &SendFailure, session: &str) -> bool {
    let refused = has_started(failure)
        || is_settled(&failure.message)
        || matches!(failure.message.as_str(), CHANGED | BEING_SENT | BUSY);
    failure.unanswered() || (!refused && notchling_cluster::Qualified::parse(session).is_some())
}

pub(super) fn tool_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Claude => t::chat::outbox_tool_claude(),
        Tool::Codex => t::chat::outbox_tool_codex(),
        Tool::Antigravity => t::chat::outbox_tool_antigravity(),
        Tool::Notchling => t::chat::outbox_tool_notchling(),
    }
}

pub fn status_icon(status: &Status, a: Appearance) -> Div {
    let (glyph, ink) = match status {
        Status::Editing => (Icon::Edit, Ink::TextFaint),
        Status::MayBeIn
        | Status::MayBeInHolding(_)
        | Status::NotSent
        | Status::NeverRead(_)
        | Status::AnswerUnseen
        | Status::BoxHasText(_)
        | Status::BoxHoldsThis => (Icon::Warning, Ink::Needs),
        Status::Unreadable
        | Status::LoginNeeded
        | Status::CantWake(_)
        | Status::NeedsTrust(_)
        | Status::StartupQuestion(_) => (Icon::Warning, Ink::Needs),
        Status::Stopped => (Icon::Stop, Ink::TextFaint),
        Status::NotFound => (Icon::Fail, Ink::Needs),
        Status::NeedsAnswer => (Icon::Question, Ink::Needs),
        _ => (Icon::Clock, Ink::TextFaint),
    };
    icon(glyph, 13.0, ink, a).flex_shrink_0()
}

pub fn countdown(until_ms: i64, now_ms: i64) -> String {
    let left = ((until_ms - now_ms).max(0) + 999) / 1000;
    format!("{}:{:02}", left / 60, left % 60)
}

fn under_home(folder: &str) -> String {
    let home = notchling_platform::paths::home().unwrap_or_default();
    crate::chat::format::short_path(folder, &home)
}

fn holding(line: &str, until_ms: Option<i64>, now_ms: Option<i64>) -> String {
    match until_ms.zip(now_ms) {
        Some((until, now)) => {
            let left = t::chat::outbox_hold_left(&countdown(until, now));
            format!("{line} · {left}")
        }
        None => line.to_owned(),
    }
}

pub fn bubble_line(bubble: &Bubble, now_ms: i64) -> String {
    let line = status_line_at(&bubble.status, Some(now_ms));
    if bubble.joined > 1 {
        format!(
            "{} · {line}",
            t::chat::outbox_joined(i64::from(bubble.joined))
        )
    } else {
        line
    }
}

#[cfg(test)]
pub fn status_line(status: &Status) -> String {
    status_line_at(status, None)
}

pub fn status_line_at(status: &Status, now_ms: Option<i64>) -> String {
    match status {
        Status::Queued => t::chat::outbox_queued().to_owned(),
        Status::QueuedRetry => t::chat::outbox_retry().to_owned(),
        Status::CantWake(None) => t::chat::outbox_wake_unknown().to_owned(),
        Status::CantWake(Some(why)) if wake_open_elsewhere(why) => {
            t::chat::outbox_wake_elsewhere().to_owned()
        }
        Status::CantWake(Some(why)) => t::chat::outbox_wake(shortened(why).trim_end_matches('.')),
        Status::Waking => t::chat::outbox_waking().to_owned(),
        Status::NeedsTrust(folder) => t::chat::outbox_untrusted(&under_home(folder)),
        Status::Checking => t::chat::outbox_checking().to_owned(),
        Status::Unreadable => t::chat::outbox_unreadable().to_owned(),
        Status::LoginNeeded => t::chat::outbox_login_needed().to_owned(),
        Status::WaitingDialog => t::chat::outbox_dialog().to_owned(),
        Status::StartupQuestion(what) => t::chat::outbox_startup(&shortened(what)),
        Status::NeedsAnswer => t::chat::outbox_answer().to_owned(),
        Status::Busy(Busy::Tasks {
            count,
            commands: true,
        }) => t::chat::outbox_busy_commands(*count),
        Status::Busy(Busy::Tasks {
            count,
            commands: false,
        }) => t::chat::outbox_busy_tasks(*count),
        Status::Busy(Busy::Replying) => t::chat::outbox_busy_replying().to_owned(),
        Status::Busy(Busy::Running { since_ms }) => match now_ms {
            Some(now) => format!(
                "{} · {}",
                t::chat::outbox_running(),
                work_stats((now - since_ms) / 1000, 0)
            ),
            None => t::chat::outbox_running().to_owned(),
        },
        Status::Busy(Busy::Command) => t::chat::outbox_busy_command().to_owned(),
        Status::Busy(Busy::SameCommand) => t::chat::outbox_busy_same_command().to_owned(),
        Status::Busy(Busy::Unconfirmed) => t::chat::outbox_busy_unconfirmed().to_owned(),
        Status::Busy(Busy::Compacting) => t::chat::outbox_busy_compacting().to_owned(),
        Status::WaitsForTurn => t::chat::outbox_turn().to_owned(),
        Status::WaitsForQueue(tool) => t::chat::outbox_wait_queue(tool_name(*tool)),
        Status::WaitsForPrevious => t::chat::outbox_wait_unsure().to_owned(),
        Status::Editing => t::chat::outbox_editing_row().to_owned(),
        Status::Sending => t::chat::outbox_sending().to_owned(),
        Status::QueuedInSession(tool) => t::chat::outbox_in_queue(tool_name(*tool)),
        Status::QueuedWhileCompacting(tool) => {
            t::chat::outbox_in_queue_compacting(tool_name(*tool))
        }
        Status::Sent => t::chat::outbox_sent().to_owned(),
        Status::MayBeIn => t::chat::outbox_maybe().to_owned(),
        Status::NotSent => t::chat::outbox_not_sent().to_owned(),
        Status::NeverRead(until) => holding(t::chat::outbox_never_read(), *until, now_ms),
        Status::AnswerUnseen => t::chat::outbox_answer_unseen().to_owned(),
        Status::MayBeInHolding(until) => holding(t::chat::outbox_maybe(), Some(*until), now_ms),
        Status::BoxHasText(text) => t::chat::outbox_box(&shortened(text)),
        Status::BoxHoldsThis => t::chat::outbox_box_same().to_owned(),
        Status::Stopped => t::chat::outbox_stopped().to_owned(),
        Status::NotFound => t::chat::outbox_gone().to_owned(),
    }
}

const SHOWN_MAX: usize = 160;

fn shortened(text: &str) -> String {
    match text.char_indices().nth(SHOWN_MAX) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_owned(),
    }
}

pub fn button_label(button: Button) -> &'static str {
    match button {
        Button::Edit => t::chat::outbox_edit(),
        Button::Remove => t::chat::outbox_remove(),
        Button::Retry => t::chat::outbox_retry_send(),
        Button::MarkAsSent => t::chat::outbox_mark_sent(),
        Button::ClearBoxAndSend => t::chat::outbox_clear_send(),
        Button::ResumeAndSend => t::chat::outbox_resume_send(),
        Button::TrustFolder => t::chat::outbox_trust_folder(),
        Button::ShowTerminal => t::chat::outbox_show_terminal(),
        Button::CopyAttach => t::chat::outbox_copy_attach(),
        Button::Dismiss => t::chat::dialog_dismiss(),
        Button::Steer => t::chat::outbox_steer(),
        Button::TakeBack => t::chat::outbox_take_back(),
        Button::StopCommand => t::chat::outbox_stop_command(),
    }
}

pub fn button_id(button: Button) -> &'static str {
    match button {
        Button::Edit => "outbox-edit",
        Button::Remove => "outbox-remove",
        Button::Retry => "outbox-retry",
        Button::MarkAsSent => "outbox-mark-sent",
        Button::ClearBoxAndSend => "outbox-clear-send",
        Button::ResumeAndSend => "outbox-resume-send",
        Button::TrustFolder => "outbox-trust-folder",
        Button::ShowTerminal => "outbox-show-terminal",
        Button::CopyAttach => "outbox-copy-attach",
        Button::Dismiss => "outbox-dismiss",
        Button::Steer => "outbox-steer",
        Button::TakeBack => "outbox-take-back",
        Button::StopCommand => "outbox-stop-command",
    }
}

pub fn is_main(button: Button) -> bool {
    matches!(
        button,
        Button::Retry | Button::ClearBoxAndSend | Button::ResumeAndSend
    )
}

pub fn send_request(row: &str, text: &str, pick: Option<&Pick>) -> Request {
    let request = Request::send(row, text);
    match pick.and_then(options_of) {
        Some(options) => request.with_options(options),
        None => request,
    }
}

fn options_of(pick: &Pick) -> Option<Value> {
    let mut options = json!({});
    if let Some(model) = &pick.model {
        options["model"] = json!(model);
    }
    if let Some(effort) = &pick.effort {
        options["effort"] = json!(effort);
    }
    (pick.model.is_some() || pick.effort.is_some()).then_some(options)
}

pub const HOLD_RENEW_MS: i64 = HOLD_LEASE_MS / 4;

pub fn hold_due(editing: Option<&Editing>, held_ms: i64, now_ms: i64) -> bool {
    editing.is_some_and(|open| !open.is_saving()) && now_ms - held_ms >= HOLD_RENEW_MS
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Save {
    #[default]
    Settled,
    Asked(String),
    Unanswered(String),
}

impl Save {
    pub fn sent(&self) -> Option<&str> {
        match self {
            Save::Settled => None,
            Save::Asked(sent) | Save::Unanswered(sent) => Some(sent),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Editing {
    pub chat_row: String,
    pub outbox_id: String,
    pub session: String,
    pub before: String,
    pub was: String,
    pub round: u64,
    pub save: Save,
}

#[derive(Debug, PartialEq)]
pub struct Begin {
    pub request: Request,
    pub draft_after: Option<String>,
    pub shows_queued: bool,
}

pub fn begin(editing: Option<&Editing>, send: Request, text: &str) -> Begin {
    match editing {
        Some(editing) => Begin {
            request: Request::outbox_edit(&editing.outbox_id, &editing.session, text, &editing.was),
            draft_after: None,
            shows_queued: false,
        },
        None => Begin {
            request: send,
            draft_after: Some(String::new()),
            shows_queued: true,
        },
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct EditEnd {
    pub leave: bool,
    pub draft: Option<String>,
    pub note: Option<String>,
    pub refresh: bool,
    pub unsure: Option<String>,
}

impl Editing {
    pub fn finished(&self, result: Result<(), &str>, text: &str) -> EditEnd {
        match result {
            Ok(()) => EditEnd {
                leave: true,
                draft: Some(self.before.clone()),
                note: None,
                refresh: false,
                unsure: None,
            },
            Err(CHANGED) => EditEnd {
                leave: false,
                draft: None,
                note: Some(t::chat::outbox_changed().to_owned()),
                refresh: true,
                unsure: None,
            },
            Err(message) if is_settled(message) => self.gone(text, t::chat::outbox_already_sent()),
            Err(message) => EditEnd {
                leave: false,
                draft: None,
                note: Some(message.to_owned()),
                refresh: false,
                unsure: None,
            },
        }
    }

    pub fn refused(&self, failure: &SendFailure, text: &str) -> EditEnd {
        if has_started(failure) {
            return self.gone(text, &failure.message);
        }
        self.finished(Err(&failure.message), text)
    }

    pub fn removed(&self, why: &str, text: &str) -> EditEnd {
        let note = match why {
            "sent" | "joined" => t::chat::outbox_already_sent(),
            _ => t::chat::outbox_not_queued(),
        };
        self.gone(text, note)
    }

    fn gone(&self, text: &str, note: &str) -> EditEnd {
        let unsure = self.unsure(text);
        EditEnd {
            leave: true,
            draft: Some(self.left(text)),
            note: unsure.is_none().then(|| note.to_owned()),
            refresh: false,
            unsure,
        }
    }

    pub fn hold_refused(&self, failure: &SendFailure, text: &str) -> EditEnd {
        let message = failure.message.as_str();
        if has_started(failure) || is_settled(message) {
            return self.refused(failure, text);
        }
        let stays = text != self.was || self.unanswered().is_some();
        EditEnd {
            leave: !stays,
            draft: (!stays).then(|| self.before.clone()),
            note: Some(message.to_owned()),
            refresh: false,
            unsure: None,
        }
    }

    pub fn saved(&self, sent: &str, text: &str) -> EditEnd {
        let mut end = self.finished(Ok(()), text);
        end.draft = Some(both(added(sent, text), &self.before));
        end
    }

    pub fn own(&self, text: &str) -> bool {
        let typed = text.trim();
        !typed.is_empty() && typed != self.was.trim()
    }

    pub fn after(&self, sent: &str, failure: &SendFailure) -> Save {
        match may_have_gone_in(failure, &self.session) {
            true => Save::Unanswered(sent.to_owned()),
            false => self.save.clone(),
        }
    }

    pub fn is_open_with(&self, text: &str) -> bool {
        self.own(text) || self.unanswered().is_some()
    }

    pub fn is_saving(&self) -> bool {
        matches!(self.save, Save::Asked(_))
    }

    pub fn unanswered(&self) -> Option<&str> {
        self.save.sent().filter(|sent| self.own(sent))
    }

    pub fn left(&self, text: &str) -> String {
        let unsent = match self.unanswered() {
            _ if !self.own(text) => "",
            Some(sent) => since(sent, text).unwrap_or_default(),
            None => text,
        };
        both(unsent, &self.before)
    }

    pub fn unsure(&self, text: &str) -> Option<String> {
        let sent = self.unanswered()?;
        let reworded = self.own(text) && since(sent, text).is_none();
        Some(if reworded { text } else { sent }.trim().to_owned())
    }

    pub fn went_in(&mut self, shown: &str) -> bool {
        let known = self
            .unanswered()
            .is_some_and(|sent| sent.trim() == shown.trim());
        if known {
            self.was = shown.to_owned();
            self.save = Save::Settled;
        }
        known
    }

    pub fn current_text<'a>(&self, rows: &'a [OutboxRow]) -> Option<&'a str> {
        rows.iter()
            .find(|row| row.id == self.outbox_id)
            .map(|row| row.text.as_str())
            .filter(|text| *text != self.was)
    }

    pub fn cancelled(&self) -> String {
        self.before.clone()
    }

    pub fn is_lost(&self, rows: &[OutboxRow]) -> bool {
        !rows.iter().any(|row| row.id == self.outbox_id)
    }

    pub fn lost(&self, chat_row: &str, rows: &[OutboxRow]) -> bool {
        self.chat_row == chat_row && !self.is_saving() && self.is_lost(rows)
    }

    pub fn same_edit(&self, other: &Editing) -> bool {
        self.outbox_id == other.outbox_id && self.round == other.round
    }
}

pub fn both(first: &str, then: &str) -> String {
    match (first.is_empty(), then.is_empty()) {
        (true, _) => then.to_owned(),
        (_, true) => first.to_owned(),
        _ => format!("{first}\n\n{then}"),
    }
}

pub fn holds_words(text: &str, sent: &str) -> bool {
    let typed_on = text
        .trim()
        .strip_prefix(sent.trim())
        .is_some_and(|more| !more.contains(char::is_whitespace));
    let mut have = text.split_whitespace();
    typed_on
        || sent
            .split_whitespace()
            .all(|word| have.any(|other| other == word))
}

fn added<'a>(sent: &str, text: &'a str) -> &'a str {
    since(sent, text).unwrap_or(text)
}

fn since<'a>(sent: &str, text: &'a str) -> Option<&'a str> {
    let typed = text.trim();
    if typed.is_empty() || typed == sent.trim() {
        return Some("");
    }
    if let Some(after) = text.strip_prefix(sent) {
        if after.starts_with(char::is_whitespace) || sent.ends_with(char::is_whitespace) {
            return Some(after.trim());
        }
    }
    if let Some(ahead) = text.strip_suffix(sent) {
        if ahead.ends_with(char::is_whitespace) || sent.starts_with(char::is_whitespace) {
            return Some(ahead.trim());
        }
    }
    None
}

pub fn settle_edit(current: Option<&Editing>, asked: &Editing, end: EditEnd) -> Option<EditEnd> {
    current.filter(|now| now.same_edit(asked)).map(|_| end)
}

pub fn attachments_for(editing: Option<&Editing>, row: &str, files: Vec<PathBuf>) -> Vec<PathBuf> {
    match editing {
        Some(editing) if editing.chat_row == row => Vec::new(),
        _ => files,
    }
}

#[cfg(test)]
#[path = "outbox_asked_words_tests.rs"]
mod asked_words_tests;

#[cfg(test)]
#[path = "outbox_rows_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "outbox_box_same_tests.rs"]
mod box_same_tests;

#[cfg(test)]
#[path = "outbox_queue_tests.rs"]
mod queue_tests;

#[cfg(test)]
#[path = "outbox_blocker_tests.rs"]
mod blocker_tests;
