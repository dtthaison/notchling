use notchling_engine::catalog::ModelInfo;
use notchling_engine::sessions::continue_on::{self, Mode, Refusal, Tool, Wish};
use notchling_locale as t;
use serde_json::Value;

use crate::accounts::menu::{targets, Place};
use crate::accounts::store::Snapshot;
use crate::acting::Request;
use crate::chat::data::Tool as RowTool;

pub const MAIN: &str = "main";

pub const TOOLS: [Tool; 3] = [Tool::Claude, Tool::Codex, Tool::Antigravity];

pub fn tool_of(tool: RowTool) -> Option<Tool> {
    match tool {
        RowTool::Claude => Some(Tool::Claude),
        RowTool::Codex => Some(Tool::Codex),
        RowTool::Antigravity => Some(Tool::Antigravity),
        RowTool::Notchling => None,
    }
}

pub fn wire_word(tool: Tool) -> &'static str {
    match tool {
        Tool::Claude => "claude",
        Tool::Codex => "codex",
        Tool::Antigravity => "agy",
    }
}

pub fn tool_title(tool: Tool) -> &'static str {
    match tool {
        Tool::Claude => t::chat::tool_claude_code(),
        Tool::Codex => t::chat::tool_codex(),
        Tool::Antigravity => t::chat::tool_antigravity(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub name: String,
}

pub fn accounts_of(snapshot: &Snapshot) -> Vec<Account> {
    let mut list = Vec::new();
    for target in targets(snapshot) {
        match target.place {
            Place::Main => list.push(Account {
                label: if target.account.is_some() {
                    target.title
                } else {
                    t::chat::continue_main_login().to_owned()
                },
                value: MAIN.to_owned(),
            }),
            Place::Lane(path) => {
                if let Some(lane) = snapshot.lanes.iter().find(|l| l.path == path) {
                    list.push(Account {
                        label: target.title,
                        value: lane.name.clone(),
                    });
                }
            }
            Place::Saved(_) | Place::Active | Place::Account(_) => {}
        }
    }
    list
}

pub fn models_of(catalog: &[ModelInfo]) -> Vec<Model> {
    catalog
        .iter()
        .map(|m| Model {
            id: m.id.clone(),
            name: m.name.clone(),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Editing,
    Sending,
    Done(String),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub session: String,
    pub name: String,
    pub from: Tool,
    pub accounts: Vec<Account>,
    pub models: Vec<Model>,
    pub account: Option<usize>,
    pub model: Option<usize>,
    pub tool: Option<Tool>,
    pub stage: Stage,
}

impl Card {
    pub fn open(
        session: &str,
        name: &str,
        from: Tool,
        accounts: Vec<Account>,
        models: Vec<Model>,
    ) -> Card {
        Card {
            session: session.to_owned(),
            name: name.to_owned(),
            from,
            accounts,
            models,
            account: None,
            model: None,
            tool: None,
            stage: Stage::Editing,
        }
    }

    fn editable(&self) -> bool {
        matches!(self.stage, Stage::Editing | Stage::Failed(_))
    }

    pub fn account_value(&self) -> Option<&str> {
        self.account
            .and_then(|i| self.accounts.get(i))
            .map(|a| a.value.as_str())
    }

    pub fn model_id(&self) -> Option<&str> {
        self.model
            .and_then(|i| self.models.get(i))
            .map(|m| m.id.as_str())
            .filter(|_| self.models_listed())
    }

    pub fn target_tool(&self) -> Tool {
        self.tool.unwrap_or(self.from)
    }

    pub fn models_listed(&self) -> bool {
        self.target_tool() == Tool::Claude
    }

    fn wish(&self) -> Wish<'_> {
        Wish {
            tool: self.tool,
            account: self.account_value(),
            model: self.model_id(),
        }
    }

    pub fn mode(&self) -> Result<Mode, Refusal> {
        continue_on::mode(self.from, &self.wish())
    }

    pub fn tool_refusal(&self, to: Tool) -> Option<&'static str> {
        let wish = Wish {
            tool: Some(to),
            account: None,
            model: Some("-"),
        };
        continue_on::mode(self.from, &wish)
            .err()
            .map(|_| t::chat::continue_tool_not_yet_tip())
    }

    pub fn refusal(&self) -> Option<&'static str> {
        match self.mode() {
            Err(Refusal::NothingChosen) | Ok(_) => None,
            Err(why) => Some(why.message()),
        }
    }

    pub fn hint(&self) -> Option<&'static str> {
        match self.mode() {
            Ok(Mode::Resume) => Some(t::chat::continue_same_hint()),
            Ok(Mode::Handoff(_)) => Some(t::chat::continue_other_hint()),
            Err(_) => None,
        }
    }

    pub fn ready(&self) -> bool {
        self.editable() && self.mode().is_ok()
    }

    pub fn pick_account(&mut self, index: Option<usize>) {
        if self.editable() {
            self.account = index.filter(|i| *i < self.accounts.len());
        }
    }

    pub fn pick_model(&mut self, index: Option<usize>) {
        if self.editable() {
            self.model = index.filter(|i| *i < self.models.len());
        }
    }

    pub fn pick_tool(&mut self, tool: Option<Tool>) {
        if !self.editable() {
            return;
        }
        if let Some(to) = tool {
            if self.tool_refusal(to).is_some() {
                return;
            }
        }
        self.tool = tool;
    }

    pub fn request(&self) -> Request {
        Request::continue_on(
            &self.session,
            self.account_value(),
            self.model_id(),
            self.tool.map(wire_word),
        )
    }

    pub fn begin(&mut self) -> bool {
        if !self.ready() {
            return false;
        }
        self.stage = Stage::Sending;
        true
    }

    pub fn finished(&mut self, result: Result<Value, String>) {
        if self.stage != Stage::Sending {
            return;
        }
        self.stage = match result {
            Ok(_) => Stage::Done(t::chat::continue_done(&self.name)),
            Err(text) => Stage::Failed(text),
        };
    }

    pub fn status(&self) -> Option<String> {
        match &self.stage {
            Stage::Sending => Some(t::chat::continue_working().to_owned()),
            Stage::Done(text) | Stage::Failed(text) => Some(text.clone()),
            Stage::Editing => None,
        }
    }

    pub fn problem(&self) -> bool {
        matches!(self.stage, Stage::Failed(_))
    }

    pub fn done(&self) -> bool {
        matches!(self.stage, Stage::Done(_))
    }
}

pub fn limit_offered(fraction: f32) -> bool {
    fraction >= 1.0
}
