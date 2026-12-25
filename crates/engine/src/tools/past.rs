use crate::contract::Tool;
use crate::sessions::history::Item;
use crate::sessions::{Agent, AgentGroup, AgentTarget};
use crate::tools::codex::list as codex_list;
use crate::tools::notchling_agent::list as notchling_list;
use std::path::Path;

pub const LABEL: &str = "Exited";

pub fn agent(item: Item) -> Agent {
    let tool = Tool::of_session(&item.id).unwrap_or(Tool::Claude);
    let mut agent = match tool {
        Tool::Codex => codex_list::finished(
            bare(tool, &item.id),
            &item.title,
            &item.folder,
            item.path,
            item.modified_ms,
        ),
        Tool::Notchling => notchling_list::finished(
            bare(tool, &item.id),
            &item.title,
            &item.folder,
            item.path,
            item.modified_ms,
        ),
        Tool::Claude | Tool::Antigravity => claude(item),
    };
    agent.label = LABEL.to_owned();
    agent
}

fn bare(tool: Tool, id: &str) -> &str {
    id.strip_prefix(tool.row_prefix()).unwrap_or(id)
}

fn claude(item: Item) -> Agent {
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
