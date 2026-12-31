use notchling_kit::Ink;
use notchling_locale as t;
use serde_json::Value;

use super::assistant::{fill, Memory, Page, SkillRow, SoulVersionRow, TurnRow, MEMORY_AMBER};

pub const USER_CAP: usize = 1_375;
pub const MEMORY_CAP: usize = 2_200;
pub const CORES: [(&str, usize); 2] = [("user", USER_CAP), ("memory", MEMORY_CAP)];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Conversation,
    Soul,
    Memory,
    Skills,
    Journal,
    Media,
    Actions,
}

impl Tab {
    pub const ALL: [Tab; 7] = [
        Tab::Conversation,
        Tab::Soul,
        Tab::Memory,
        Tab::Skills,
        Tab::Journal,
        Tab::Media,
        Tab::Actions,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Tab::Conversation => "conversation",
            Tab::Soul => "soul",
            Tab::Memory => "memory",
            Tab::Skills => "skills",
            Tab::Journal => "journal",
            Tab::Media => "media",
            Tab::Actions => "actions",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Tab::Conversation => t::bots::assistant_tab_conversation(),
            Tab::Soul => t::bots::assistant_tab_soul(),
            Tab::Memory => t::bots::assistant_tab_memory(),
            Tab::Skills => t::bots::assistant_tab_skills(),
            Tab::Journal => t::bots::assistant_tab_journal(),
            Tab::Media => t::bots::assistant_tab_media(),
            Tab::Actions => t::bots::assistant_tab_actions(),
        }
    }

    pub fn from_key(key: &str) -> Tab {
        Tab::ALL
            .into_iter()
            .find(|t| t.key() == key)
            .unwrap_or_default()
    }

    pub fn options() -> Vec<(String, String)> {
        Tab::ALL
            .iter()
            .map(|t| (t.key().to_owned(), t.title().to_owned()))
            .collect()
    }
}

pub fn turn_ink(state: &str) -> Ink {
    match state {
        "running" => Ink::Working,
        "answered" => Ink::Done,
        "parked" | "interrupted" => Ink::Needs,
        "refused" | "failed" => Ink::Expired,
        _ => Ink::TextFaint,
    }
}

pub fn turn_word(state: &str) -> &'static str {
    match state {
        "running" => t::bots::assistant_turn_running(),
        "answered" => t::bots::assistant_turn_answered(),
        "refused" => t::bots::assistant_turn_refused(),
        "parked" => t::bots::assistant_turn_parked(),
        "failed" => t::bots::assistant_turn_failed(),
        _ => t::bots::assistant_turn_interrupted(),
    }
}

pub fn status_ink(paused: bool, turns: &[TurnRow]) -> Ink {
    if paused {
        Ink::Needs
    } else if turns.iter().any(|t| t.state == "running") {
        Ink::Working
    } else {
        Ink::Done
    }
}

pub fn gauge_ink(fill: f32) -> Ink {
    if fill >= MEMORY_AMBER {
        Ink::Needs
    } else {
        Ink::Accent
    }
}

pub fn fill_line(memory: &Memory, core: &str, cap: usize) -> (f32, String) {
    let f = fill(memory, core, cap);
    let percent = (f * 100.0).round() as i64;
    (f, t::bots::assistant_fill(&percent.to_string()))
}

pub fn core_title(core: &str) -> &'static str {
    if core == "user" {
        t::bots::assistant_core_user()
    } else {
        t::bots::assistant_core_memory()
    }
}

pub fn current_version(versions: &[SoulVersionRow]) -> Option<u64> {
    versions.iter().map(|v| v.version).max()
}

pub fn can_revert(versions: &[SoulVersionRow], version: u64) -> bool {
    current_version(versions).is_some_and(|c| c != version)
}

pub fn can_save_soul(edited: &str, saved: &str) -> bool {
    !edited.trim().is_empty() && edited != saved
}

pub fn can_say(text: &str) -> bool {
    !text.trim().is_empty()
}

pub fn change_of(reply: &Value) -> Option<String> {
    reply
        .get("change")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

pub fn skill_toggle_word(skill: &SkillRow) -> &'static str {
    if skill.enabled {
        t::bots::assistant_skill_off()
    } else {
        t::bots::assistant_skill_on()
    }
}

pub fn skill_ink(skill: &SkillRow) -> Ink {
    if skill.origin_changed {
        Ink::Needs
    } else if skill.enabled {
        Ink::Done
    } else {
        Ink::TextFaint
    }
}

pub fn turn_lines(turn: &TurnRow, clock: &dyn Fn(i64) -> String) -> Vec<String> {
    let mut lines = Vec::new();
    match turn.note.as_str() {
        "rebuilt" => lines.push(t::bots::assistant_rebuilt().to_owned()),
        "renewed" => lines.push(t::bots::assistant_renewed().to_owned()),
        _ => {}
    }
    if let Some(until) = turn.moved_until.filter(|_| !turn.moved_from.is_empty()) {
        lines.push(t::bots::assistant_moved(
            &brain_label(&turn.moved_from),
            &clock(until),
        ));
    }
    if turn.back && !turn.brain.is_empty() {
        lines.push(t::bots::assistant_back(&brain_label(&turn.brain)));
    }
    let out = turn.signed_out.iter();
    lines.extend(out.map(|account| t::delegate::seat_signed_out(account)));
    lines
}

pub fn brain_label(key: &str) -> String {
    let (tool, account) = key.split_once(':').unwrap_or((key, ""));
    let tool = match tool {
        "claude" => t::chat::tool_claude_code(),
        "codex" => t::chat::tool_codex(),
        "agy" => t::chat::tool_antigravity(),
        other => other,
    };
    if account.is_empty() || account == "active" {
        return tool.to_owned();
    }
    t::bots::assistant_brain(tool, account)
}

pub fn reason_words(reason: &str) -> &str {
    match reason {
        "guard_unsaved" => t::bots::assistant_guard_unsaved(),
        "guard_unset" => t::bots::assistant_guard_unset(),
        "guard_no_tool" => t::bots::assistant_guard_no_tool(),
        other => other,
    }
}

pub fn starts_conversation(page: &Page, turn: &TurnRow) -> bool {
    page.current_from.as_deref() == Some(turn.id.as_str())
}

pub fn turns_newest_first(page: &Page) -> Vec<&TurnRow> {
    let mut rows: Vec<&TurnRow> = page.turns.iter().collect();
    rows.sort_by_key(|t| std::cmp::Reverse(t.started));
    rows
}

pub const FOLD_LINES: usize = 3;
pub const FOLD_CHARS: usize = 240;

pub fn needs_fold(text: &str) -> bool {
    text.chars().count() > FOLD_CHARS || text.lines().count() > FOLD_LINES
}

pub fn journal_days(v: &Value) -> Vec<String> {
    v.get("days")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|d| d.as_str().map(str::to_owned))
        .collect()
}

pub fn journal_day(v: &Value) -> Option<String> {
    v.get("day").and_then(Value::as_str).map(str::to_owned)
}

pub fn older(days: &[String], day: &str) -> Option<String> {
    let at = days.iter().position(|d| d == day)?;
    days.get(at + 1).cloned()
}

pub fn newer(days: &[String], day: &str) -> Option<String> {
    let at = days.iter().position(|d| d == day)?;
    at.checked_sub(1).and_then(|i| days.get(i)).cloned()
}
