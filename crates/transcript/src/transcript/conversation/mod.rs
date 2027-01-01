#[cfg(test)]
mod effort_tests;
mod glance;
pub(crate) mod held;
mod join;
mod open_shells;
#[cfg(test)]
mod open_shells_bench_tests;
#[cfg(test)]
mod open_shells_tests;
mod parser;
mod queue;
#[cfg(test)]
mod queue_invisible_tests;
mod repl;
mod sources;
#[cfg(test)]
mod stopped_tests;
mod tools;
mod user;

pub use glance::{
    context_tokens as subagent_context_tokens, peek as peek_subagent, recent as recent_subagent,
};
pub use join::earlier_message_paths;
pub use open_shells::{open_shells, open_shells_of, OpenShellsReader};
pub use parser::Parser;
pub(crate) use parser::MAX_LINE;
pub use sources::stable_user_ids;
pub(crate) use tools::{clip, written_lines};
pub use tools::{diff_lines, make_call, pretty, result_text};
pub use user::{model_id_in_confirmation, user_item};

use super::limits;
use super::model::Conversation;
use super::tail::{Cursors, LineParser, Spot, LONG_LINE_SCAN};
use std::sync::{Arc, OnceLock};

pub struct SubagentParser(Parser);

impl Default for SubagentParser {
    fn default() -> Self {
        SubagentParser(Parser::for_subagent())
    }
}

impl LineParser for SubagentParser {
    fn consume(&mut self, line: &[u8]) {
        self.0.consume(line);
    }

    fn consume_oversized(&mut self, head: &[u8], len: u64, spot: Option<Spot<'_>>) {
        self.0.consume_oversized(head, len, spot);
    }
}

pub const SESSION_TAILS: u64 = 32;

pub const SUBAGENT_TAILS: u64 = 16;

const SESSIONS: usize = 60;

const SUBAGENTS: usize = 30;

fn session_cursors() -> &'static Cursors<Parser, Arc<Conversation>> {
    static CURSORS: OnceLock<Cursors<Parser, Arc<Conversation>>> = OnceLock::new();
    CURSORS.get_or_init(|| {
        Cursors::chat_handing_over(
            SESSIONS,
            |p: &mut Parser| Arc::new(p.hand_over()),
            |p, shown| p.take_back(held::items(shown)),
        )
        .skipping_lines_over(MAX_LINE, LONG_LINE_SCAN)
        .holding_tails(limits::current().session_tails)
        .weighing(limits::current().session_bytes, held::bytes)
    })
}

fn subagent_cursors() -> &'static Cursors<SubagentParser, Arc<Conversation>> {
    static CURSORS: OnceLock<Cursors<SubagentParser, Arc<Conversation>>> = OnceLock::new();
    CURSORS.get_or_init(|| {
        Cursors::chat_handing_over(
            SUBAGENTS,
            |p: &mut SubagentParser| Arc::new(p.0.hand_over()),
            |p, shown| p.0.take_back(held::items(shown)),
        )
        .skipping_lines_over(MAX_LINE, LONG_LINE_SCAN)
        .holding_tails(limits::current().subagent_tails)
        .weighing(limits::current().subagent_bytes, held::bytes)
    })
}

pub fn weight(shown: &Arc<Conversation>) -> usize {
    held::bytes(shown)
}

pub(crate) fn held_sessions() -> (usize, usize) {
    session_cursors().held()
}

pub(crate) fn held_subagents() -> (usize, usize) {
    subagent_cursors().held()
}

pub(crate) fn held_joined() -> (usize, usize) {
    join::held()
}

pub fn read_shared(path: &str) -> Arc<Conversation> {
    join::read(path)
}

pub fn is_current(path: &str) -> bool {
    session_cursors().is_current(path)
}

pub fn read(path: &str) -> Conversation {
    (*read_shared(path)).clone()
}

pub fn read_subagent_shared(path: &str) -> Arc<Conversation> {
    subagent_cursors().read(path).unwrap_or_default()
}

pub fn read_subagent(path: &str) -> Conversation {
    (*read_subagent_shared(path)).clone()
}
