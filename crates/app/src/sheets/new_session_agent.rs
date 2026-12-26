use notchling_locale as t;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use notchling_engine::tools::notchling_agent::trust;

use super::new_session::{AccountChoice, NewSession, Pick, Section, Stage};
use super::new_session_model::ModelField;
use crate::accounts::agent::Endpoint;
use crate::acting::Request;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentMode {
    Plan,
    #[default]
    Ask,
    Edits,
    Auto,
    Full,
}

impl AgentMode {
    pub const ALL: [AgentMode; 5] = [
        AgentMode::Plan,
        AgentMode::Ask,
        AgentMode::Edits,
        AgentMode::Auto,
        AgentMode::Full,
    ];

    pub fn id(self) -> &'static str {
        match self {
            AgentMode::Plan => "plan",
            AgentMode::Ask => "ask",
            AgentMode::Edits => "edits",
            AgentMode::Auto => "auto",
            AgentMode::Full => "full",
        }
    }

    pub fn parse(id: &str) -> Option<AgentMode> {
        AgentMode::ALL
            .into_iter()
            .find(|m| m.id() == id.trim().to_lowercase())
    }

    pub fn title(self) -> &'static str {
        match self {
            AgentMode::Plan => t::settings::agent_default_mode_plan(),
            AgentMode::Ask => t::settings::agent_default_mode_ask(),
            AgentMode::Edits => t::settings::agent_default_mode_edits(),
            AgentMode::Auto => t::chat::sheet_agent_mode_auto(),
            AgentMode::Full => t::chat::sheet_agent_mode_full(),
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            AgentMode::Plan => t::chat::sheet_agent_mode_plan_detail(),
            AgentMode::Ask => t::chat::sheet_agent_mode_ask_detail(),
            AgentMode::Edits => t::chat::sheet_agent_mode_edits_detail(),
            AgentMode::Auto => t::chat::sheet_agent_mode_auto_detail(),
            AgentMode::Full => t::chat::sheet_agent_mode_full_detail(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentOptions {
    pub model: Option<usize>,
    pub field: ModelField,
    pub mode: AgentMode,
    pub network: bool,
    pub home: Option<PathBuf>,
    pub trusted: BTreeSet<String>,
    pub offered: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentDefaults {
    pub endpoint: Option<String>,
    pub mode: Option<String>,
    pub picked: Option<String>,
}

pub fn endpoint_choices(endpoints: &[Endpoint], default: Option<&str>) -> Vec<AccountChoice> {
    endpoints
        .iter()
        .map(|e| {
            let preferred = e
                .probe
                .as_ref()
                .and_then(|p| p.model.clone())
                .filter(|m| e.models.contains(m));
            let detail = if default.is_some_and(|d| d.eq_ignore_ascii_case(&e.name)) {
                t::chat::sheet_agent_default().to_owned()
            } else {
                e.host.clone()
            };
            AccountChoice {
                title: e.name.clone(),
                detail,
                section: Section::Notchling,
                pick: Pick::Agent {
                    endpoint: e.name.clone(),
                    models: e.models.clone(),
                    preferred,
                },
            }
        })
        .collect()
}

impl NewSession {
    pub fn with_agent(
        mut self,
        endpoints: &[Endpoint],
        defaults: &AgentDefaults,
        home: Option<PathBuf>,
    ) -> NewSession {
        let default = defaults.endpoint.as_deref().map(str::to_owned);
        self.accounts
            .extend(endpoint_choices(endpoints, default.as_deref()));
        self.agent.home = home;
        self.agent.offered = true;
        if let Some(mode) = defaults
            .mode
            .as_deref()
            .and_then(AgentMode::parse)
            .filter(|m| *m != AgentMode::Full)
        {
            self.agent.mode = mode;
        }
        let wanted = defaults.picked.as_deref().map(str::to_owned).or(default);
        if let Some(name) = wanted {
            let found = self
                .accounts
                .iter()
                .position(|a| matches!(&a.pick, Pick::Agent { endpoint, .. } if endpoint.eq_ignore_ascii_case(&name)));
            if found.is_some() {
                self.account = found;
            }
        }
        self.agent_picked();
        self
    }

    pub fn agent_selected(&self) -> bool {
        self.agent_pick().is_some()
    }

    fn agent_pick(&self) -> Option<(&str, &[String], Option<&str>)> {
        match &self.accounts.get(self.account?)?.pick {
            Pick::Agent {
                endpoint,
                models,
                preferred,
            } => Some((endpoint, models, preferred.as_deref())),
            _ => None,
        }
    }

    pub fn agent_endpoint(&self) -> Option<&str> {
        self.agent_pick().map(|(endpoint, ..)| endpoint)
    }

    pub fn agent_models(&self) -> &[String] {
        self.agent_pick().map_or(&[], |(_, models, _)| models)
    }

    pub fn agent_model(&self) -> Option<&str> {
        let models = self.agent_models();
        models.get(self.agent.model?).map(String::as_str)
    }

    pub fn agent_ready(&self) -> bool {
        !self.agent_selected()
            || self.agent_model().is_some() && self.agent.field.checking.is_none()
    }

    pub(super) fn agent_picked(&mut self) {
        self.agent.field = ModelField::default();
        self.agent.model = self.agent_pick().and_then(|(_, models, preferred)| {
            preferred
                .and_then(|p| models.iter().position(|m| m == p))
                .or((!models.is_empty()).then_some(0))
        });
    }

    pub fn pick_model(&mut self, i: usize) {
        if self.busy() {
            return;
        }
        if i < self.agent_models().len() {
            self.agent.model = Some(i);
            self.agent.field = ModelField::default();
            self.reset_stage();
        }
    }

    pub fn set_mode(&mut self, mode: AgentMode) {
        if self.busy() {
            return;
        }
        self.agent.mode = mode;
        self.reset_stage();
    }

    pub fn toggle_network(&mut self) {
        if self.busy() {
            return;
        }
        self.agent.network = !self.agent.network;
        self.reset_stage();
    }

    pub fn agent_trusted(&self, folder: &str) -> bool {
        self.agent.trusted.contains(folder)
            || self
                .agent
                .home
                .as_deref()
                .is_some_and(|home| trust::listed(home, Path::new(folder)))
    }

    pub(super) fn start_agent(&mut self) -> Option<Request> {
        let (endpoint, folder) = {
            let (account, folder) = self.chosen()?;
            let Pick::Agent { endpoint, .. } = &account.pick else {
                return None;
            };
            (endpoint.clone(), folder.to_owned())
        };
        let model = self.agent_model()?.to_owned();
        if !self.agent_trusted(&folder) {
            self.stage = Stage::Untrusted;
            return None;
        }
        if self.agent.mode == AgentMode::Full && !self.confirming() {
            self.stage = Stage::Confirm {
                message: t::chat::sheet_agent_full_confirm().to_owned(),
                button: t::chat::sheet_agent_full_start().to_owned(),
            };
            return None;
        }
        self.stage = Stage::Starting;
        Some(Request::agent_session(
            &folder,
            &endpoint,
            &model,
            self.agent.mode.id(),
            self.agent.network,
        ))
    }

    pub(super) fn trust_agent(&mut self) -> Option<Request> {
        let folder = self.chosen()?.1.to_owned();
        self.stage = Stage::Trusting;
        Some(Request::agent_trust(&folder))
    }

    pub(super) fn agent_trust_done(&mut self) {
        if !self.agent_selected() {
            return;
        }
        if let Some((_, folder)) = self.chosen() {
            let folder = folder.to_owned();
            self.agent.trusted.insert(folder);
        }
    }

    pub fn trust_note(&self, folder: &str) -> String {
        if self.agent_selected() {
            t::chat::sheet_agent_trust_text(folder)
        } else {
            super::new_session::trust_text(folder)
        }
    }

    pub(super) fn agent_footer(&self) -> Option<String> {
        let (endpoint, models, _) = self.agent_pick()?;
        if models.is_empty() {
            return Some(t::chat::sheet_agent_no_models().to_owned());
        }
        let (_, folder) = self.chosen()?;
        let model = self.agent_model()?;
        Some(t::chat::sheet_agent_chosen(
            endpoint,
            model,
            &super::new_session::folder_title(folder, &self.folders),
        ))
    }

    pub fn full_warning(&self) -> Option<&'static str> {
        (self.agent_selected() && self.agent.mode == AgentMode::Full)
            .then(t::chat::sheet_agent_full_warning)
    }

    pub fn endpoints_missing(&self) -> bool {
        !self
            .accounts
            .iter()
            .any(|a| matches!(a.pick, Pick::Agent { .. }))
    }
}

static DRAFTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn draft(folder: &str, now_ms: i64) -> crate::chat::data::Session {
    use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
    let project = Path::new(folder)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(folder)
        .to_owned();
    let host = t::chat::tool_notchling_agent();
    let agent = Agent {
        id: format!(
            "{}{now_ms}-{}",
            crate::tools::requests::NOTCHLING_DRAFT_PREFIX,
            DRAFTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ),
        name: t::chat::sheet_draft_name(host),
        project,
        cwd: folder.to_owned(),
        group: AgentGroup::Completed,
        label: t::chat::sheet_draft_label().to_owned(),
        detail: None,
        since_ms: now_ms,
        target: AgentTarget::Resume {
            session_id: String::new(),
            cwd: folder.to_owned(),
        },
        suggested_reply: None,
        transcript_path: None,
        host: host.to_owned(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    };
    crate::chat::data::Session {
        agent,
        tool: crate::chat::data::Tool::Notchling,
        transcript: None,
    }
}

#[cfg(test)]
#[path = "new_session_agent_tests.rs"]
mod tests;
