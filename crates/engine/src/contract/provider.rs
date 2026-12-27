use super::channel::{self, Channel};
use super::subagents::{Subagents, UNPORTED};
use super::{Capability, SessionAction, Support, Tool};
use crate::control::slash::SlashCommand;
use crate::sessions::history::Item;
use crate::sessions::Agent;
use crate::tools::past;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removal {
    ForGood,
    ToTrash,
    KeepsConversation,
}

pub trait Provider: Send + Sync {
    fn tool(&self) -> Tool;
    fn support(&self, c: Capability) -> Support;
    fn wired(&self) -> &'static [Capability];
    fn removal(&self) -> Removal;

    fn channels(&self) -> &'static [&'static dyn Channel] {
        channel::of(self.tool())
    }

    fn subagents(&self) -> &dyn Subagents {
        &UNPORTED
    }

    fn finished_row(&self, item: Item) -> Agent {
        past::plain(item)
    }

    fn slash_command(&self, _action: SessionAction) -> Option<&'static str> {
        None
    }

    fn slash_commands(&self, _home: &Path, _cwd: &str) -> Option<Vec<SlashCommand>> {
        None
    }
}
