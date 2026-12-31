use std::path::Path;
use std::sync::Arc;

use notchling_engine::bots::personal::chat_view::{self, BotChat, ROW_PREFIX};
use notchling_engine::bots::personal::turn_log::Turn;
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
use notchling_engine::transcript::model::Conversation;
use notchling_locale as t;

use crate::bots::assistant::TurnRow;
use crate::bots::assistant_page::turn_lines;

pub const HOST: &str = "bot";

pub fn is_row(id: &str) -> bool {
    id.starts_with(ROW_PREFIX)
}

pub fn agent_of(chat: &BotChat) -> Agent {
    let group = if chat.running {
        AgentGroup::Working
    } else {
        AgentGroup::Completed
    };
    let detail = chat
        .current
        .then(|| t::chat::bot_current().to_owned())
        .or_else(|| (!chat.title.is_empty()).then(|| chat.title.clone()));
    Agent {
        id: chat.row_id(),
        name: chat.bot.clone(),
        project: chat.bot.clone(),
        cwd: String::new(),
        group,
        label: chat.title.clone(),
        detail,
        since_ms: chat.last,
        target: AgentTarget::Job(chat.row_id()),
        suggested_reply: None,
        transcript_path: None,
        host: HOST.to_owned(),
        headless: true,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: chat.latest && !chat.running,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

pub fn rows(data_dir: &Path, now_ms: i64) -> Vec<(Agent, std::path::PathBuf)> {
    chat_view::chats(data_dir, now_ms)
        .iter()
        .map(|c| (agent_of(c), c.path.clone()))
        .collect()
}

fn row_of(turn: &Turn) -> TurnRow {
    TurnRow {
        id: turn.id.clone(),
        note: turn.note.clone().unwrap_or_default(),
        brain: turn.brain.clone().unwrap_or_default(),
        moved_from: turn.moved_from.clone().unwrap_or_default(),
        moved_until: turn.moved_until,
        back: turn.back,
        signed_out: turn.signed_out.clone(),
        ..TurnRow::default()
    }
}

pub fn notes(turn: &Turn, offset: i64) -> Vec<String> {
    turn_lines(&row_of(turn), &|at| {
        crate::sheets::client_check::clock_text(at, offset)
    })
}

pub fn conversation(id: &str, path: &Path, now_ms: i64) -> Arc<Conversation> {
    let Some(row) = chat_view::parse_row(id) else {
        return Arc::default();
    };
    let offset = notchling_engine::pages::clock::local_offset_secs(now_ms as f64 / 1000.0);
    Arc::new(chat_view::transcript_of(&row, path, &|t| notes(t, offset)))
}

pub fn bot_of(id: &str) -> Option<(String, String)> {
    chat_view::parse_row(id).map(|r| (r.organization, r.bot))
}
