use notchling_locale as t;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::SystemTime;

use notchling_engine::contract::{Registry, Tool};
use notchling_engine::transcript::model::Conversation;
use notchling_engine::transcript::subagents::{Status as SubagentStatus, Subagent, Via};
use notchling_kit::ToolMark;
use notchling_kit::{Icon, Ink, Status};

use super::delegated::Placed;
use super::format::tokens;
use super::inspector::{Mark, SubagentRow};
use super::paging::{Item, TreeShown};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub context: Option<u64>,
    pub doing: Option<String>,
    pub cwd: Option<String>,
}

impl Facts {
    pub fn of_conversation(conversation: &Conversation) -> Facts {
        Facts {
            context: Some(conversation.facts.context_tokens),
            doing: None,
            cwd: None,
        }
    }
}

pub fn subagent_row(agent: &Subagent, read: Option<&Facts>) -> SubagentRow {
    subagent_row_on(agent, read, None)
}

pub fn subagent_row_on(
    agent: &Subagent,
    read: Option<&Facts>,
    placed: Option<&Placed>,
) -> SubagentRow {
    let (status, word, mark) = match agent.status {
        SubagentStatus::Running => (Status::Working, t::chat::status_running(), Mark::Spinner),
        SubagentStatus::Completed => (
            Status::Done,
            t::chat::done(),
            Mark::Icon(Icon::Done, Ink::Done),
        ),
        SubagentStatus::NeedsChecks => (
            Status::Done,
            t::chat::status_done_needs_checks(),
            Mark::Icon(Icon::Done, Ink::Done),
        ),
        SubagentStatus::Failed => (
            Status::Needs,
            t::chat::status_failed(),
            Mark::Icon(Icon::Failed, Ink::Expired),
        ),
        SubagentStatus::Stopped => (
            Status::Needs,
            t::chat::status_stopped(),
            Mark::Icon(Icon::Failed, Ink::TextFaint),
        ),
        SubagentStatus::Quiet => (
            Status::Done,
            t::chat::status_not_running(),
            Mark::Icon(Icon::Clock, Ink::TextFaint),
        ),
    };
    let model = [agent.model.as_deref(), agent.effort.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    let kind = (agent.agent_type != "general-purpose" && !agent.agent_type.is_empty())
        .then_some(agent.agent_type.as_str());
    let handed_over = agent.origin.via == Via::Delegated;
    let parts = if handed_over {
        let machine = placed.map(|p| p.machine.as_str()).filter(|m| !m.is_empty());
        let account = placed.and_then(|p| p.account.as_deref());
        let split = agent.origin.tool == Tool::Claude
            && machine.is_some()
            && account.is_some_and(|a| agent.agent_type == t::chat::delegated_claude(a));
        let (tool, after) = if split {
            (t::chat::delegated_claude_bare(), account)
        } else {
            (agent.agent_type.as_str(), None)
        };
        vec![
            Some(word),
            Some(tool).filter(|t| !t.is_empty()),
            machine,
            after,
            (!model.is_empty()).then_some(model.as_str()),
        ]
    } else {
        vec![
            Some(word),
            (!model.is_empty()).then_some(model.as_str()),
            kind,
        ]
    };
    let context = read.and_then(|f| f.context).filter(|n| *n > 0).map(tokens);
    let detail = parts
        .into_iter()
        .flatten()
        .chain(context.as_deref())
        .collect::<Vec<_>>()
        .join(" · ");
    SubagentRow {
        id: agent.id.clone(),
        description: agent.description.clone(),
        detail,
        status,
        status_word: word.to_owned(),
        running: agent.is_running(),
        mark,
        tool: match agent.origin.tool {
            Tool::Claude => ToolMark::Claude,
            Tool::Codex => ToolMark::Codex,
            Tool::Antigravity => ToolMark::Antigravity,
            Tool::Notchling => ToolMark::Notchling,
        },
        doing: read
            .filter(|_| agent.is_running())
            .and_then(|f| f.doing.clone()),
        cwd: read.and_then(|f| f.cwd.clone()),
        started_ms: (agent.started * 1000.0) as i64,
        depth: agent.depth.max(1),
        children: 0,
        open: false,
        more_after: Vec::new(),
    }
}

pub fn decorate(rows: &mut [SubagentRow], shown: &TreeShown) {
    for (row, entry) in rows.iter_mut().zip(&shown.entries) {
        row.depth = entry.depth;
        row.children = entry.children;
        row.open = entry.open;
    }
    for more in &shown.more {
        if let Some(row) = rows.get_mut(more.after) {
            row.more_after.push((more.group.clone(), more.next));
        }
    }
}

impl Item for Subagent {
    fn id(&self) -> &str {
        &self.id
    }

    fn running(&self) -> bool {
        self.is_running()
    }
}

pub trait Peek {
    fn read(&self, agent: &Subagent) -> Facts;
}

pub struct Disk(pub Arc<Registry>);

impl Default for Disk {
    fn default() -> Self {
        Disk(Arc::new(Registry::standard()))
    }
}

impl Peek for Disk {
    fn read(&self, agent: &Subagent) -> Facts {
        let glance = self.0.glance(agent);
        Facts {
            context: glance.as_ref().and_then(|g| g.tokens),
            cwd: glance.as_ref().and_then(|g| g.cwd.clone()),
            doing: glance
                .and_then(|g| g.recent)
                .map(|c| super::activity::doing(&c)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

fn stamp_of(path: &str) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(Stamp {
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}

struct Kept {
    stamp: Stamp,
    running: bool,
    facts: Facts,
}

pub struct SubagentRows<P: Peek = Disk> {
    peek: P,
    kept: HashMap<String, Kept>,
}

impl Default for SubagentRows<Disk> {
    fn default() -> Self {
        SubagentRows::new(Disk::default())
    }
}

impl<P: Peek> SubagentRows<P> {
    pub fn new(peek: P) -> Self {
        SubagentRows {
            peek,
            kept: HashMap::new(),
        }
    }

    pub fn rows(&mut self, agents: &[Subagent], shown: &[usize]) -> Vec<SubagentRow> {
        self.rows_on(agents, shown, &HashMap::new())
    }

    pub fn rows_on(
        &mut self,
        agents: &[Subagent],
        shown: &[usize],
        machines: &HashMap<String, Placed>,
    ) -> Vec<SubagentRow> {
        let rows = shown
            .iter()
            .filter_map(|&i| agents.get(i))
            .map(|agent| {
                let facts = self.facts(agent);
                subagent_row_on(agent, facts.as_ref(), machines.get(&agent.id))
            })
            .collect();
        self.kept
            .retain(|path, _| agents.iter().any(|a| a.path == *path));
        rows
    }

    fn facts(&mut self, agent: &Subagent) -> Option<Facts> {
        if agent.path.is_empty() {
            return None;
        }
        let stamp = stamp_of(&agent.path)?;
        let running = agent.is_running();
        if let Some(kept) = self.kept.get(&agent.path) {
            if kept.stamp == stamp && (kept.running || !running) {
                return Some(kept.facts.clone());
            }
        }
        let facts = self.peek.read(agent);
        self.kept.insert(
            agent.path.clone(),
            Kept {
                stamp,
                running,
                facts: facts.clone(),
            },
        );
        Some(facts)
    }
}

#[cfg(test)]
#[path = "subagent_rows_tests.rs"]
mod tests;
