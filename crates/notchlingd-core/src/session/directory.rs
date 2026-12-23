use crate::agent_launch::Listed;
use notchling_agent::defaults::Defaults;
use notchling_engine::control::slash::SlashCommand;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Offered {
    Live(Vec<String>),
    Loading,
    #[default]
    Closed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetState {
    #[default]
    Running,
    Resumable,
    Ended,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub id: String,
    pub tool: &'static str,
    pub folder: String,
    pub name: String,
    pub remote: bool,
    pub state: TargetState,
    pub also: Vec<String>,
}

pub trait Directory: Send + Sync {
    fn find(&self, id: &str) -> Option<Target>;
    fn find_removable(&self, id: &str) -> Option<Target> {
        self.find(id)
    }
    fn organization(&self, folder: &str) -> String;
    fn trusted(&self, tool: &str, folder: &str) -> bool;
    fn folder_exists(&self, folder: &str) -> bool;
    fn endpoint(&self, name: &str) -> Option<Listed>;
    fn session_endpoint(&self, _id: &str) -> Option<String> {
        None
    }
    fn session_models(&self, _id: &str) -> Offered {
        Offered::Closed
    }
    fn agent_defaults(&self) -> Defaults {
        Defaults::default()
    }
    fn slash_commands(&self, _target: &Target) -> Option<Vec<SlashCommand>> {
        None
    }
    fn account_dir(&self, _account: &str) -> Option<Option<String>> {
        None
    }
    fn gist(&self, _id: &str) -> notchling_engine::sessions::continue_on::Gist {
        notchling_engine::sessions::continue_on::Gist::default()
    }
}
