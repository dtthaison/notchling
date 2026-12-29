use notchling_locale as t;
use std::collections::BTreeSet;
use std::path::Path;

use notchling_engine::contract::chrome::adapter as chrome_adapter;
use notchling_engine::contract::Tool as ContractTool;
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};

use crate::accounts::menu::{Place, Target};
use crate::accounts::model::{ANTIGRAVITY, CODEX};
use crate::accounts::wire::{Outcome, Provider, ProviderAccount};
use crate::acting::{self, Acting, Control, Request};
use crate::chat::data::{Session, Tool};
use crate::sheets::new_session_agent::AgentOptions;
use crate::sheets::run_on::{Remote, RunOn, RunTarget};
use crate::tools::requests::{AGY_DRAFT_PREFIX, CLAUDE_DRAFT_PREFIX, CODEX_DRAFT_PREFIX};

pub const MAX_FOLDERS: usize = 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountChoice {
    pub title: String,
    pub detail: String,
    pub section: Section,
    pub pick: Pick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Claude,
    Codex,
    Antigravity,
    Notchling,
}

impl Section {
    pub const ALL: [Section; 4] = [
        Section::Claude,
        Section::Codex,
        Section::Antigravity,
        Section::Notchling,
    ];

    pub fn contract(self) -> notchling_engine::contract::Tool {
        match self {
            Section::Claude => notchling_engine::contract::Tool::Claude,
            Section::Codex => notchling_engine::contract::Tool::Codex,
            Section::Antigravity => notchling_engine::contract::Tool::Antigravity,
            Section::Notchling => notchling_engine::contract::Tool::Notchling,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Section::Claude => t::chat::tool_claude_code(),
            Section::Codex => t::chat::tool_codex(),
            Section::Antigravity => t::chat::tool_antigravity(),
            Section::Notchling => t::chat::tool_notchling_agent(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Claude(Option<String>),
    ClaudeSaved(String),
    Tool {
        provider: String,
        account: String,
        switch: bool,
    },
    Agent {
        endpoint: String,
        models: Vec<String>,
        preferred: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    Request(Request),
    Lane {
        account: String,
    },
    Draft {
        provider: String,
        account: String,
        switch: bool,
        folder: String,
        chrome: Option<bool>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Choosing,
    Starting,
    Untrusted,
    Trusting,
    ServiceLost(String),
    ConfirmRestart(String),
    Restarting,
    Failed(String),
    Confirm { message: String, button: String },
    Sent(String),
    Started,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSession {
    pub accounts: Vec<AccountChoice>,
    pub folders: Vec<String>,
    pub account: Option<usize>,
    pub folder: Option<usize>,
    pub stage: Stage,
    pub home: String,
    pub run_on: RunOn,
    pub target: RunTarget,
    pub chrome: bool,
    pub chrome_default: bool,
    pub chrome_defaults: Vec<(String, bool)>,
    pub agent: AgentOptions,
}

pub fn accounts(
    targets: &[Target],
    agents: &[Agent],
    providers: &[Provider],
) -> Vec<AccountChoice> {
    let claude = |title: &str, detail: &str, pick: Pick| AccountChoice {
        title: title.to_owned(),
        detail: detail.to_owned(),
        section: Section::Claude,
        pick,
    };
    let mut list: Vec<AccountChoice> = targets
        .iter()
        .filter_map(|t| {
            Some(match &t.place {
                Place::Main => claude(&t.title, t::chat::sheet_main_login(), Pick::Claude(None)),
                Place::Lane(path) => claude(
                    &t.title,
                    t::chat::sheet_lane(),
                    Pick::Claude(Some(path.clone())),
                ),
                Place::Saved(account) => claude(
                    &t.title,
                    t::chat::sheet_opens_lane(),
                    Pick::ClaudeSaved(account.clone()),
                ),
                Place::Active | Place::Account(_) => return None,
            })
        })
        .collect();
    if list.is_empty() {
        list.push(claude(
            t::chat::tool_claude_code(),
            t::chat::sheet_main_login(),
            Pick::Claude(None),
        ));
        let lanes: BTreeSet<&str> = agents
            .iter()
            .filter_map(|a| a.config_dir.as_deref())
            .collect();
        list.extend(lanes.into_iter().map(|dir| {
            claude(
                last_part(dir),
                t::chat::sheet_lane(),
                Pick::Claude(Some(dir.to_owned())),
            )
        }));
    }
    for (id, section) in [(CODEX, Section::Codex), (ANTIGRAVITY, Section::Antigravity)] {
        let Some(p) = providers.iter().find(|p| p.id == id && p.available) else {
            continue;
        };
        let active = p.active_id.as_deref();
        let mut usable: Vec<&ProviderAccount> = p
            .accounts
            .iter()
            .filter(|acc| Some(acc.id.as_str()) == active || (acc.switchable && !acc.needs_login))
            .collect();
        usable.sort_by_key(|acc| Some(acc.id.as_str()) != active);
        let tool = |title: &str, detail: String, account: &str, switch: bool| AccountChoice {
            title: title.to_owned(),
            detail,
            section,
            pick: Pick::Tool {
                provider: id.to_owned(),
                account: account.to_owned(),
                switch,
            },
        };
        for acc in &usable {
            let in_use = Some(acc.id.as_str()) == active;
            let detail = if in_use {
                t::chat::sheet_in_use().to_owned()
            } else {
                t::chat::sheet_switches(section.title())
            };
            list.push(tool(&acc.email, detail, &acc.id, !in_use));
        }
        if usable.is_empty() {
            if let Some(title) = &p.unlisted_active_title {
                list.push(tool(title, t::chat::sheet_in_use().to_owned(), "", false));
            }
        }
    }
    list
}

pub fn folders(saved: &[String], agents: &[Agent]) -> Vec<String> {
    let mut by_age: Vec<&Agent> = agents.iter().filter(|a| !a.cwd.is_empty()).collect();
    by_age.sort_by_key(|a| std::cmp::Reverse(a.since_ms));
    let mut seen = BTreeSet::new();
    saved
        .iter()
        .map(String::as_str)
        .chain(by_age.into_iter().map(|a| a.cwd.as_str()))
        .filter(|f| seen.insert(f.to_owned()))
        .take(MAX_FOLDERS)
        .map(str::to_owned)
        .collect()
}

fn last_part(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
}

pub fn draft_session(provider: &str, folder: &str, now_ms: i64) -> Option<Session> {
    let (prefix, tool) = match provider {
        CODEX => (CODEX_DRAFT_PREFIX, Tool::Codex),
        ANTIGRAVITY => (AGY_DRAFT_PREFIX, Tool::Antigravity),
        _ => return None,
    };
    Some(draft_row(format!("{prefix}{now_ms}"), tool, folder, now_ms))
}

pub fn claude_draft(job: &str, folder: &str, config_dir: Option<&str>, now_ms: i64) -> Session {
    let mut draft = draft_row(
        format!("{CLAUDE_DRAFT_PREFIX}{job}"),
        Tool::Claude,
        folder,
        now_ms,
    );
    draft.agent.target = AgentTarget::Job(job.to_owned());
    draft.agent.config_dir = config_dir.map(str::to_owned);
    draft
}

fn draft_row(id: String, tool: Tool, folder: &str, now_ms: i64) -> Session {
    let host = tool.title();
    let project = last_part(folder).to_owned();
    let agent = Agent {
        id,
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
    Session {
        agent,
        tool,
        transcript: None,
    }
}

pub fn folder_title(path: &str, among: &[String]) -> String {
    let name = last_part(path);
    let shared = among
        .iter()
        .any(|other| other != path && last_part(other) == name);
    match Path::new(path).parent().and_then(|p| p.file_name()) {
        Some(parent) if shared => format!("{}/{name}", parent.to_string_lossy()),
        _ => name.to_owned(),
    }
}

pub fn parent_line(path: &str, home: &str) -> String {
    let parent = Path::new(path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    match parent.strip_prefix(home) {
        Some(rest) if !home.is_empty() => format!("~{rest}"),
        _ => parent,
    }
}

impl NewSession {
    pub fn new(accounts: Vec<AccountChoice>, folders: Vec<String>, home: &str) -> NewSession {
        NewSession {
            account: (!accounts.is_empty()).then_some(0),
            folder: (!folders.is_empty()).then_some(0),
            accounts,
            folders,
            stage: Stage::Choosing,
            home: home.to_owned(),
            run_on: RunOn::default(),
            target: RunTarget::default(),
            chrome: false,
            chrome_default: false,
            chrome_defaults: Vec::new(),
            agent: AgentOptions::default(),
        }
    }

    pub fn with_chrome(mut self, on: bool) -> NewSession {
        self.chrome = on;
        self.chrome_default = on;
        self
    }

    pub fn with_chrome_defaults(mut self, defaults: Vec<(String, bool)>) -> NewSession {
        self.chrome_defaults = defaults;
        self.chrome = self.tool_default();
        self
    }

    fn chrome_tool(&self) -> Option<ContractTool> {
        let account = self.account.and_then(|i| self.accounts.get(i))?;
        match account.pick {
            Pick::Agent { .. } => None,
            _ => Some(account.section.contract()),
        }
    }

    fn tool_default(&self) -> bool {
        let Some(tool) = self.chrome_tool() else {
            return self.chrome_default;
        };
        match self
            .chrome_defaults
            .iter()
            .find(|(name, _)| name == tool.name())
        {
            Some((_, on)) => *on,
            None => tool == Section::ALL[0].contract() && self.chrome_default,
        }
    }

    pub fn chrome_offered(&self) -> bool {
        !self.on_worker()
            && self
                .chrome_tool()
                .and_then(chrome_adapter)
                .is_some_and(|a| a.supported())
    }

    fn draft_chrome(&self) -> Option<bool> {
        if !self.chrome_offered() {
            return None;
        }
        match (self.chrome, self.tool_default()) {
            (true, _) => Some(true),
            (false, true) => Some(false),
            (false, false) => None,
        }
    }

    pub fn toggle_chrome(&mut self) {
        if self.busy() {
            return;
        }
        self.chrome = !self.chrome;
        self.reset();
    }

    fn chrome_flags(&self) -> Vec<String> {
        match (self.chrome, self.chrome_default) {
            (true, _) => vec!["--chrome".to_owned()],
            (false, true) => vec!["--no-chrome".to_owned()],
            (false, false) => Vec::new(),
        }
    }

    pub fn pick_account(&mut self, i: usize) {
        if self.busy() {
            return;
        }
        if i < self.accounts.len() {
            let before = self.chrome_tool();
            self.account = Some(i);
            if before != self.chrome_tool() {
                self.chrome = self.tool_default();
            }
            if !self.on_worker() {
                self.target.remote = Remote::of_section(self.accounts[i].section);
            }
            self.agent_picked();
            self.reset();
        }
    }

    pub fn pick_folder(&mut self, i: usize) {
        if self.busy() {
            return;
        }
        if i < self.folders.len() {
            self.folder = Some(i);
            self.reset();
        }
    }

    pub fn add_folder(&mut self, path: &str) {
        if self.busy() {
            return;
        }
        self.folders.retain(|f| f != path);
        self.folders.insert(0, path.to_owned());
        self.folders.truncate(MAX_FOLDERS);
        self.folder = Some(0);
        self.reset();
    }

    pub(super) fn reset_stage(&mut self) {
        self.reset();
    }

    fn reset(&mut self) {
        if matches!(
            self.stage,
            Stage::Untrusted
                | Stage::ServiceLost(_)
                | Stage::ConfirmRestart(_)
                | Stage::Failed(_)
                | Stage::Confirm { .. }
                | Stage::Sent(_)
        ) {
            self.stage = Stage::Choosing;
        }
    }

    pub(super) fn chosen(&self) -> Option<(&AccountChoice, &str)> {
        Some((
            self.accounts.get(self.account?)?,
            self.folders.get(self.folder?)?,
        ))
    }

    pub fn busy(&self) -> bool {
        matches!(
            self.stage,
            Stage::Starting | Stage::Trusting | Stage::Restarting
        )
    }

    pub fn start_control(&self, acting: Acting) -> Control {
        let gate = acting.control();
        if !gate.enabled {
            return gate;
        }
        let ready = if self.on_worker() {
            self.remote_ready()
        } else {
            self.chosen().is_some() && !self.busy() && self.agent_ready()
        };
        Control {
            enabled: ready,
            tooltip: None,
        }
    }

    pub fn start(&mut self) -> Option<Request> {
        if self.on_worker() {
            return self.dispatch_request();
        }
        if self.agent_selected() {
            return self.start_agent();
        }
        let flags = self.chrome_flags();
        let (account, folder) = self.chosen()?;
        let Pick::Claude(dir) = &account.pick else {
            return None;
        };
        let request = Request::new_session(folder, dir.as_deref(), &flags);
        self.stage = Stage::Starting;
        Some(request)
    }

    pub fn plan(&mut self) -> Option<Plan> {
        if self.on_worker() {
            return self.dispatch_request().map(Plan::Request);
        }
        let (account, folder) = self.chosen()?;
        let plan = match account.pick.clone() {
            Pick::Claude(_) | Pick::Agent { .. } => return self.start().map(Plan::Request),
            Pick::ClaudeSaved(account) => Plan::Lane { account },
            Pick::Tool {
                provider,
                account,
                switch,
            } => Plan::Draft {
                provider,
                account,
                switch,
                folder: folder.to_owned(),
                chrome: self.draft_chrome(),
            },
        };
        self.stage = Stage::Starting;
        Some(plan)
    }

    pub fn lane_made(&mut self, result: Result<String, String>) -> Option<Request> {
        match result {
            Ok(path) => {
                let i = self.account?;
                let choice = self.accounts.get_mut(i)?;
                choice.pick = Pick::Claude(Some(path));
                choice.detail = t::chat::sheet_lane().to_owned();
                self.start()
            }
            Err(message) => {
                self.stage = Stage::Failed(message);
                None
            }
        }
    }

    pub fn switched(&mut self, result: Result<Outcome, String>) -> bool {
        match result {
            Ok(Outcome::Done { .. }) => {
                self.stage = Stage::Started;
                true
            }
            Ok(Outcome::NeedsConfirmation {
                message, button, ..
            }) => {
                self.stage = Stage::Confirm { message, button };
                false
            }
            Err(message) => {
                self.stage = Stage::Failed(message);
                false
            }
        }
    }

    pub fn confirming(&self) -> bool {
        matches!(self.stage, Stage::Confirm { .. })
    }

    pub fn started(&mut self, result: Result<(), String>) {
        self.stage = match result {
            Ok(()) => Stage::Started,
            Err(message) if !self.on_worker() && acting::is_untrusted(&message) => Stage::Untrusted,
            Err(message) => Stage::Failed(message),
        };
    }

    pub fn service_lost(&mut self, lane: String) {
        self.stage = Stage::ServiceLost(lane);
    }

    pub fn restart_pending(&self) -> bool {
        matches!(self.stage, Stage::ServiceLost(_) | Stage::ConfirmRestart(_))
    }

    pub fn restart_step(&mut self) -> Option<Request> {
        match std::mem::replace(&mut self.stage, Stage::Choosing) {
            Stage::ServiceLost(lane) => {
                self.stage = Stage::ConfirmRestart(lane);
                None
            }
            Stage::ConfirmRestart(lane) => {
                let request = Request::restart_lane_service(&lane);
                self.stage = Stage::Restarting;
                Some(request)
            }
            other => {
                self.stage = other;
                None
            }
        }
    }

    pub fn restarted(&mut self, result: Result<(), String>) -> Option<Request> {
        match result {
            Ok(()) => self.start(),
            Err(message) => {
                self.stage = Stage::Failed(message);
                None
            }
        }
    }

    pub fn trust(&mut self) -> Option<Request> {
        if self.stage != Stage::Untrusted {
            return None;
        }
        if self.agent_selected() {
            return self.trust_agent();
        }
        let (account, folder) = self.chosen()?;
        let Pick::Claude(dir) = &account.pick else {
            return None;
        };
        let request = Request::trust_folder(folder, dir.as_deref());
        self.stage = Stage::Trusting;
        Some(request)
    }

    pub fn trusted(&mut self, result: Result<(), String>) -> Option<Request> {
        match result {
            Ok(()) => {
                self.agent_trust_done();
                self.start()
            }
            Err(message) => {
                self.stage = Stage::Failed(message);
                None
            }
        }
    }

    pub fn cancel_trust(&mut self) {
        if self.stage == Stage::Untrusted {
            self.stage = Stage::Choosing;
        }
    }

    pub fn footer(&self) -> String {
        match &self.stage {
            Stage::Failed(message) | Stage::Confirm { message, .. } | Stage::Sent(message) => {
                message.clone()
            }
            Stage::ServiceLost(_) => t::chat::lane_service_lost().to_owned(),
            Stage::ConfirmRestart(_) => t::chat::lane_service_restart_note().to_owned(),
            Stage::Restarting => t::chat::lane_service_restarting().to_owned(),
            Stage::Untrusted if self.agent_selected() => {
                t::chat::sheet_agent_untrusted().to_owned()
            }
            Stage::Untrusted => t::chat::sheet_untrusted().to_owned(),
            Stage::Starting => t::chat::sheet_starting().to_owned(),
            Stage::Trusting => t::chat::sheet_trusting().to_owned(),
            Stage::Choosing | Stage::Started if self.on_worker() => self.remote_footer(),
            Stage::Choosing | Stage::Started if self.agent_selected() => self
                .agent_footer()
                .unwrap_or_else(|| t::chat::sheet_agent_pick().to_owned()),
            Stage::Choosing | Stage::Started => match self.chosen() {
                Some((account, folder)) => t::chat::sheet_chosen(
                    &account.title,
                    &account.detail,
                    &folder_title(folder, &self.folders),
                ),
                None => t::chat::sheet_pick().to_owned(),
            },
        }
    }

    pub fn untrusted_folder(&self) -> Option<&str> {
        matches!(self.stage, Stage::Untrusted | Stage::Trusting)
            .then(|| self.chosen().map(|(_, f)| f))
            .flatten()
    }
}

pub fn trust_text(folder: &str) -> String {
    t::chat::sheet_trust_text(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acting::off_message;
    use notchling_engine::sessions::{AgentGroup, AgentTarget};
    use serde_json::json;

    fn agent(cwd: &str, since: i64, lane: Option<&str>) -> Agent {
        Agent {
            id: format!("job:{cwd}"),
            name: last_part(cwd).into(),
            project: last_part(cwd).into(),
            cwd: cwd.into(),
            group: AgentGroup::Working,
            label: "Working".into(),
            detail: None,
            since_ms: since,
            target: AgentTarget::Job("j".into()),
            suggested_reply: None,
            transcript_path: None,
            host: "Background".into(),
            headless: false,
            config_dir: lane.map(str::to_owned),
            command: None,
            resume_session_id: None,
            at_prompt: false,
            node: None,
            worktree_path: None,
            blocker: None,
        }
    }

    fn sheet() -> NewSession {
        let agents = [
            agent("/h/work/api", 10, None),
            agent("/h/work/site", 30, Some("/h/.claude-lanes/night")),
            agent("/h/old/api", 20, None),
        ];
        NewSession::new(
            accounts(&[], &agents, &[]),
            folders(&["/h/work/new".into()], &agents),
            "/h",
        )
    }

    #[test]
    fn accounts_are_the_main_login_then_each_lane() {
        let s = sheet();
        let titles: Vec<(&str, &str)> = s
            .accounts
            .iter()
            .map(|a| (a.title.as_str(), a.detail.as_str()))
            .collect();
        assert_eq!(titles, [("Claude Code", "Main login"), ("night", "Lane")]);
        assert_eq!(
            s.accounts[1].pick,
            Pick::Claude(Some("/h/.claude-lanes/night".into()))
        );
    }

    fn provider(id: &str, active: Option<&str>, accounts: &[(&str, bool)]) -> Provider {
        Provider {
            id: id.into(),
            title: id.into(),
            available: true,
            active_id: active.map(str::to_owned),
            accounts: accounts
                .iter()
                .map(|(email, switchable)| ProviderAccount {
                    id: format!("id-{email}"),
                    email: (*email).into(),
                    plan: None,
                    needs_login: false,
                    switchable: *switchable,
                })
                .collect(),
            ..Provider::default()
        }
    }

    fn every_tool() -> NewSession {
        let targets = [
            Target {
                title: "me@a.com".into(),
                place: Place::Main,
                account: Some("a".into()),
            },
            Target {
                title: "night@b.com".into(),
                place: Place::Lane("/h/.claude-lanes/night".into()),
                account: Some("b".into()),
            },
            Target {
                title: "spare@c.com".into(),
                place: Place::Saved("c".into()),
                account: Some("c".into()),
            },
        ];
        let providers = [
            provider(
                CODEX,
                Some("id-on@x.com"),
                &[
                    ("off@x.com", true),
                    ("on@x.com", true),
                    ("locked@x.com", false),
                ],
            ),
            provider(ANTIGRAVITY, Some("id-g@y.com"), &[("g@y.com", true)]),
            Provider {
                available: false,
                ..provider("claudeDesktop", None, &[("d@z.com", true)])
            },
        ];
        NewSession::new(
            accounts(&targets, &[], &providers),
            vec!["/h/w".into()],
            "/h",
        )
    }

    #[test]
    fn every_claude_code_account_then_codex_then_antigravity() {
        let s = every_tool();
        let rows: Vec<(Section, &str, &str)> = s
            .accounts
            .iter()
            .map(|a| (a.section, a.title.as_str(), a.detail.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                (Section::Claude, "me@a.com", "Main login"),
                (Section::Claude, "night@b.com", "Lane"),
                (Section::Claude, "spare@c.com", "Opens a lane"),
                (Section::Codex, "on@x.com", "In use"),
                (Section::Codex, "off@x.com", "Switches Codex"),
                (Section::Antigravity, "g@y.com", "In use"),
            ]
        );
    }

    #[test]
    fn start_plans_a_session_a_lane_first_or_a_draft() {
        let mut s = every_tool();
        assert!(matches!(s.plan(), Some(Plan::Request(r)) if r.op == "session.new"));
        s.stage = Stage::Choosing;
        s.pick_account(2);
        assert_eq!(
            s.plan(),
            Some(Plan::Lane {
                account: "c".into()
            })
        );
        let r = s.lane_made(Ok("/h/.claude-lanes/spare".into())).unwrap();
        assert_eq!(
            r.args,
            json!({"folder": "/h/w", "config_dir": "/h/.claude-lanes/spare"})
        );
        s.stage = Stage::Choosing;
        s.pick_account(4);
        assert_eq!(
            s.plan(),
            Some(Plan::Draft {
                provider: CODEX.into(),
                account: "id-off@x.com".into(),
                switch: true,
                folder: "/h/w".into(),
                chrome: None,
            })
        );
        assert!(s.busy());
    }

    #[test]
    fn a_switch_that_needs_a_yes_asks_in_the_footer() {
        let mut s = every_tool();
        s.pick_account(4);
        s.plan();
        let ask = Outcome::NeedsConfirmation {
            title: "Switch?".into(),
            message: "Antigravity restarts.".into(),
            button: "Switch and Start".into(),
        };
        assert!(!s.switched(Ok(ask)));
        assert!(s.confirming());
        assert_eq!(s.footer(), "Antigravity restarts.");
        let done = Outcome::Done {
            state: "switched".into(),
            sign_in_url: None,
        };
        assert!(s.switched(Ok(done)));
        assert_eq!(s.stage, Stage::Started);
        assert!(!s.switched(Err("no".into())));
        assert_eq!(s.stage, Stage::Failed("no".into()));
    }

    #[test]
    fn a_draft_row_is_codex_or_antigravity_in_the_folder() {
        let codex = draft_session(CODEX, "/h/w/api", 7).unwrap();
        assert_eq!(codex.agent.id, "codex-new:7");
        assert_eq!(
            (codex.tool, codex.agent.cwd.as_str()),
            (Tool::Codex, "/h/w/api")
        );
        assert_eq!(codex.agent.project, "api");
        let agy = draft_session(ANTIGRAVITY, "/h/w", 8).unwrap();
        assert_eq!(
            (agy.agent.id.as_str(), agy.tool),
            ("agy-new:8", Tool::Antigravity)
        );
        assert!(crate::chat::used::is_draft(&agy.agent.id));
        assert_eq!(draft_session("claudeDesktop", "/h/w", 9), None);
    }

    #[test]
    fn folders_are_the_saved_then_the_newest_each_once() {
        let s = sheet();
        assert_eq!(
            s.folders,
            ["/h/work/new", "/h/work/site", "/h/old/api", "/h/work/api"]
        );
        assert_eq!(folder_title("/h/work/api", &s.folders), "work/api");
        assert_eq!(folder_title("/h/work/site", &s.folders), "site");
        assert_eq!(parent_line("/h/work/site", "/h"), "~/work");
        assert_eq!(parent_line("/srv/x", "/h"), "/srv");
        let many: Vec<String> = (0..40).map(|i| format!("/f/{i}")).collect();
        assert_eq!(folders(&many, &[]).len(), MAX_FOLDERS);
    }

    #[test]
    fn start_waits_for_acting_and_a_choice() {
        let mut s = sheet();
        assert_eq!(s.start_control(Acting::Off).tooltip, Some(off_message()));
        assert!(!s.start_control(Acting::Detached).enabled);
        assert!(s.start_control(Acting::On).enabled);
        let empty = NewSession::new(vec![], vec![], "/h");
        assert!(!empty.start_control(Acting::On).enabled);
        s.pick_account(1);
        let r = s.start().unwrap();
        assert_eq!(
            r.args,
            json!({"folder": "/h/work/new", "config_dir": "/h/.claude-lanes/night"})
        );
        assert!(s.busy() && !s.start_control(Acting::On).enabled);
        s.started(Ok(()));
        assert_eq!(s.stage, Stage::Started);
    }

    #[test]
    fn an_untrusted_folder_opens_the_pop_up_and_trusting_starts_again() {
        let mut s = sheet();
        s.start();
        s.started(Err("Workspace not trusted".into()));
        assert_eq!(s.stage, Stage::Untrusted);
        assert_eq!(s.untrusted_folder(), Some("/h/work/new"));
        assert!(s.footer().contains("hasn't trusted"));
        let trust = s.trust().unwrap();
        assert_eq!(trust.op, "folder.trust");
        assert_eq!(trust.args, json!({"folder": "/h/work/new"}));
        assert_eq!(s.trust(), None, "only from the pop-up");
        assert_eq!(
            s.untrusted_folder(),
            Some("/h/work/new"),
            "named while it trusts"
        );
        let again = s.trusted(Ok(())).unwrap();
        assert_eq!(again.op, "session.new");
        assert_eq!(s.stage, Stage::Starting);
    }

    #[test]
    fn a_lane_trusts_the_folder_in_its_own_config_folder() {
        let mut s = sheet();
        s.pick_account(1);
        s.start();
        s.started(Err("Workspace not trusted".into()));
        let trust = s.trust().unwrap();
        assert_eq!(
            trust.args,
            json!({"folder": "/h/work/new", "config_dir": "/h/.claude-lanes/night"})
        );
    }

    #[test]
    fn cancel_or_another_pick_closes_the_pop_up_and_failures_say_why() {
        let mut s = sheet();
        s.start();
        s.started(Err("Workspace not trusted".into()));
        s.cancel_trust();
        assert_eq!(s.stage, Stage::Choosing);
        s.start();
        s.started(Err("Workspace not trusted".into()));
        s.pick_folder(2);
        assert_eq!(s.stage, Stage::Choosing);
        s.start();
        s.started(Err(off_message().into()));
        assert_eq!(s.footer(), off_message());
        s.stage = Stage::Untrusted;
        s.trust();
        assert_eq!(s.trusted(Err("no tty".into())), None);
        assert_eq!(s.stage, Stage::Failed("no tty".into()));
        s.add_folder("/h/picked");
        assert_eq!((s.folder, s.folders[0].as_str()), (Some(0), "/h/picked"));
        assert_eq!(s.footer(), "Claude Code (Main login) in picked");
    }
}
