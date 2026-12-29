use crate::agent_launch::Listed;
use notchling_agent::defaults::Defaults;
use notchling_engine::contract::commands::{Command, NotLoaded};
use notchling_engine::contract::session_start::{self, Models};
use notchling_engine::contract::Tool as ToolId;
use notchling_engine::outbox::StopRecord;
use notchling_engine::sessions::fresh::Later;
use notchling_local_api::ApiError;
use serde_json::json;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Offered {
    Live(Vec<String>),
    Loading,
    #[default]
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fit {
    Offered,
    Unknown,
    Instead(Vec<String>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetState {
    #[default]
    Running,
    Unsure,
    Stopped,
    Resumable,
    Ended,
    Continued,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartAccountInfo {
    pub label: String,
    pub organization: Option<String>,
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
    fn runs(&self, _target: &Target) -> bool {
        false
    }
    fn keeps_stops(&self, _target: &Target) -> bool {
        false
    }
    fn saved_stop(&self, _target: &Target) -> Option<Result<Option<StopRecord>, String>> {
        None
    }
    fn starting(&self, _target: &Target) -> bool {
        false
    }
    fn stop_of(&self, _target: &Target) -> Option<String> {
        None
    }
    fn stop_made(&self, target: &Target) -> Option<String> {
        self.stop_of(target)
    }
    fn continued_in(&self, _target: &Target) -> Option<Later> {
        None
    }
    fn organization(&self, folder: &str) -> String;
    fn trusted(&self, tool: &str, folder: &str) -> bool;
    fn real_folder(&self, folder: &str) -> Option<String>;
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
    fn offered_instead(&self, _tool: ToolId, _model: &str) -> Option<Vec<String>> {
        None
    }
    fn fit(&self, _tool: ToolId, _model: Option<&str>, _effort: Option<&str>) -> Fit {
        Fit::Unknown
    }
    fn judges_unknown(&self, _target: &Target) -> bool {
        true
    }

    fn commands(
        &self,
        _target: &Target,
        _state: Option<&serde_json::Value>,
    ) -> Option<Result<Vec<Command>, NotLoaded>> {
        None
    }
    fn commands_in(&self, _tool: ToolId, _folder: &str) -> Option<Result<Vec<Command>, NotLoaded>> {
        None
    }
    fn account_dir(&self, _account: &str) -> Option<Option<String>> {
        None
    }
    fn start_account(&self, _tool: ToolId, _account: &str) -> Option<StartAccountInfo> {
        None
    }
    fn gist(&self, _id: &str) -> notchling_engine::sessions::continue_on::Gist {
        notchling_engine::sessions::continue_on::Gist::default()
    }
}

pub(crate) fn check_model(
    dir: &dyn Directory,
    tool: ToolId,
    model: Option<&str>,
) -> Result<(), ApiError> {
    let Some(names) = model.and_then(|model| dir.offered_instead(tool, model)) else {
        return Ok(());
    };
    let names = names.join(", ");
    Err(
        ApiError::bad_request(format!("That model isn't offered. Use one of: {names}."))
            .with_reason("bad_value")
            .with_field("field", json!("model")),
    )
}

pub(crate) fn check_listed(
    dir: &dyn Directory,
    tool: ToolId,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<bool, ApiError> {
    check_model(dir, tool, model)?;
    let picks = model.is_some() || effort.is_some();
    if !picks || session_start::of(tool).models() != Models::Listed {
        return Ok(true);
    }
    match dir.fit(tool, model, effort) {
        Fit::Offered => Ok(true),
        Fit::Unknown => Ok(false),
        Fit::Instead(names) => {
            let names = names.join(", ");
            let said = format!("That effort isn't offered. Use one of: {names}.");
            Err(ApiError::bad_request(said)
                .with_reason("bad_value")
                .with_field("field", json!("effort")))
        }
    }
}
