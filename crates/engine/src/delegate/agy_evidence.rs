use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EditEvidence {
    NoEdits,
    Edited,
    Unknown,
}

#[derive(Default)]
pub(super) struct ToolEvidence {
    calls: HashMap<String, Call>,
    declined_ids: HashSet<String>,
    work_since_decline: HashSet<String>,
    shell_declined: bool,
    declined_this_turn: bool,
    incomplete: bool,
}

#[derive(Default)]
struct Call {
    file_change: Option<bool>,
    started: bool,
    completed: bool,
}

impl ToolEvidence {
    pub(super) fn begin_turn(&mut self) {
        self.declined_this_turn = false;
        self.work_since_decline.clear();
    }

    pub(super) fn declined(&mut self, call: &Value, shell: bool) {
        if let Some(id) = tool_id(call) {
            self.declined_ids.insert(id.to_owned());
            self.calls.remove(id);
            self.work_since_decline.remove(id);
        } else {
            self.unreadable();
        }
        if shell {
            self.shell_declined = true;
            self.declined_this_turn = true;
            self.work_since_decline.clear();
        }
    }

    pub(super) fn allowed(&mut self, request: &Value) {
        if let (Some(id), Some(file_change)) = (tool_id(request), file_change(request)) {
            self.calls.entry(id.to_owned()).or_default().file_change = Some(file_change);
        }
    }

    pub(super) fn needs_follow_up(&self) -> bool {
        self.declined_this_turn && self.work_since_decline.is_empty()
    }

    pub(super) fn unreadable(&mut self) {
        self.incomplete = true;
    }

    pub(super) fn update(&mut self, update: &Value, new_call: bool) {
        let Some(id) = tool_id(update) else {
            self.unreadable();
            return;
        };
        if self.declined_ids.contains(id) {
            return;
        }
        let call = self.calls.entry(id.to_owned()).or_default();
        if let Some(file_change) = file_change(update) {
            call.file_change = Some(file_change);
        }
        let status = update.get("status").filter(|value| !value.is_null());
        let progressed = match status.and_then(Value::as_str) {
            Some("completed") => {
                call.started = true;
                !std::mem::replace(&mut call.completed, true)
            }
            Some("in_progress") => !std::mem::replace(&mut call.started, true),
            Some("failed") => {
                call.started = true;
                false
            }
            Some("pending") => false,
            None if status.is_none() => new_call && !std::mem::replace(&mut call.started, true),
            _ => {
                self.unreadable();
                false
            }
        };
        if self.declined_this_turn && progressed {
            self.work_since_decline.insert(id.to_owned());
        }
    }

    pub(super) fn edit_evidence(&self) -> Option<EditEvidence> {
        if !self.shell_declined {
            return None;
        }
        let mut incomplete = self.incomplete;
        for call in self.calls.values().filter(|call| call.completed) {
            match call.file_change {
                Some(true) => return Some(EditEvidence::Edited),
                Some(false) => {}
                None => incomplete = true,
            }
        }
        Some(if incomplete {
            EditEvidence::Unknown
        } else {
            EditEvidence::NoEdits
        })
    }
}

fn tool_id(call: &Value) -> Option<&str> {
    call.get("toolCallId")?.as_str().filter(|id| !id.is_empty())
}

fn file_change(call: &Value) -> Option<bool> {
    call.get("kind")?
        .as_str()
        .filter(|kind| !kind.is_empty())
        .map(|kind| matches!(kind, "edit" | "write" | "delete" | "move"))
}
