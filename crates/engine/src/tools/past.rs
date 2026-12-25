use crate::contract::{Registry, Tool};
use crate::sessions::history::Item;
use crate::sessions::{Agent, AgentGroup, AgentTarget};
use std::path::Path;

pub const LABEL: &str = "Exited";

pub fn agent(item: Item) -> Agent {
    let tool = Tool::of_session(&item.id).unwrap_or(Tool::Claude);
    let mut agent = Registry::standard().of(tool).finished_row(item);
    agent.label = LABEL.to_owned();
    agent
}

pub(crate) fn plain(item: Item) -> Agent {
    let project = Path::new(&item.folder)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Agent {
        id: item.id.clone(),
        name: if item.title.is_empty() {
            project.clone()
        } else {
            item.title
        },
        project,
        cwd: item.folder.clone(),
        group: AgentGroup::Completed,
        label: LABEL.to_owned(),
        detail: None,
        since_ms: item.modified_ms,
        target: AgentTarget::Resume {
            session_id: item.id,
            cwd: item.folder,
        },
        suggested_reply: None,
        transcript_path: item.path,
        host: String::new(),
        headless: false,
        config_dir: item.config_dir,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

#[cfg(test)]
#[path = "past_tests.rs"]
mod tests;
