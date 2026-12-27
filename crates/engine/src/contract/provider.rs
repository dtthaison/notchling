use super::channel::{self, Channel};
use super::commands::Commands;
use super::subagents::{Subagents, UNPORTED};
use super::{Capability, SessionAction, Support, Tool};
use crate::sessions::history::Item;
use crate::sessions::Agent;
use crate::tools::past;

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
    fn commands(&self) -> &'static dyn Commands;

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
}
