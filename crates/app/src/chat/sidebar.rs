use notchling_engine::search::SessionTool;
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
use notchling_kit::Status;
use notchling_locale as t;

use super::data::{Session, Tool};
use super::format::age;
use super::markers;
use crate::accounts::model::{ANTIGRAVITY, CODEX};
use crate::accounts::store::Snapshot;
use crate::search::wire::SessionRef;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarRow {
    pub id: String,
    pub name: String,
    pub status_line: String,
    pub age: String,
    pub status: Status,
    pub tool: Tool,
    pub config_dir: Option<String>,
    pub agent_account: Option<String>,
    pub node: Option<super::sidebar_node::NodeLabel>,
    pub takes_files: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowAccount {
    pub text: String,
    pub lane: bool,
}

pub fn shows_account(id: &str, tool: Tool) -> bool {
    tool == Tool::Claude || notchling_cluster::Qualified::parse(id).is_none()
}

pub fn row_account(tool: Tool, config_dir: Option<&str>, s: &Snapshot) -> Option<RowAccount> {
    let named = |email: &str, lane: bool| {
        (!email.is_empty()).then(|| RowAccount {
            text: email.to_owned(),
            lane,
        })
    };
    match tool {
        Tool::Claude => match config_dir {
            Some(dir) => {
                let lane = s.lanes.iter().find(|l| l.path == dir)?;
                named(lane.email.as_deref().unwrap_or(&lane.name), true)
            }
            None => {
                let active = s.claude.active.as_ref()?;
                let account = s.claude.accounts.iter().find(|a| &a.id == active)?;
                named(&account.email, false)
            }
        },
        Tool::Codex | Tool::Antigravity => {
            let id = if tool == Tool::Codex {
                CODEX
            } else {
                ANTIGRAVITY
            };
            let provider = s.providers.providers.iter().find(|p| p.id == id)?;
            let active = provider.active_id.as_ref()?;
            let account = provider.accounts.iter().find(|a| &a.id == active)?;
            named(&account.email, false)
        }
        Tool::Notchling => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub rows: Vec<SidebarRow>,
}

pub fn status_of(group: AgentGroup) -> Status {
    match group {
        AgentGroup::NeedsInput => Status::Needs,
        AgentGroup::Working => Status::Working,
        AgentGroup::Completed => Status::Done,
    }
}

fn section_title(group: AgentGroup) -> &'static str {
    match group {
        AgentGroup::NeedsInput => t::chat::needs_input(),
        AgentGroup::Working => t::chat::working(),
        AgentGroup::Completed => t::chat::done(),
    }
}

fn agent_account(session: &Session) -> Option<String> {
    if session.tool != Tool::Notchling || super::bot_list::is_row(&session.agent.id) {
        return None;
    }
    let path = session.agent.transcript_path.as_deref()?;
    let mut meta = notchling_engine::transcript::agent::meta(path)?;
    if let Some(model) = crate::tools::agent_state::in_force(path, &meta, None).model {
        meta.model = model;
    }
    notchling_engine::tools::notchling_agent::list::account_of(&meta)
}

fn row(session: &Session, now_ms: i64) -> SidebarRow {
    let agent = &session.agent;
    let status_line = match &agent.detail {
        Some(detail) if !detail.is_empty() => detail.clone(),
        _ => agent.label.clone(),
    };
    SidebarRow {
        id: agent.id.clone(),
        name: agent.name.clone(),
        status_line,
        age: age(now_ms, agent.since_ms),
        status: status_of(agent.group),
        tool: session.tool,
        config_dir: agent.config_dir.clone(),
        agent_account: agent_account(session),
        node: None,
        takes_files: super::remote_control::takes_files(agent),
    }
}

pub fn row_for(sessions: &[Session], target: &SessionRef) -> Option<String> {
    let id = target.session_id.as_str();
    let found = match target.tool {
        SessionTool::Codex => sessions
            .iter()
            .find(|s| s.tool == Tool::Codex && s.agent.id == format!("codex:{id}")),
        SessionTool::Antigravity => sessions
            .iter()
            .find(|s| s.tool == Tool::Antigravity && s.agent.id == format!("agy:{id}")),
        SessionTool::Notchling => sessions
            .iter()
            .find(|s| s.agent.id == format!("notchling:{id}")),
        SessionTool::Claude => sessions
            .iter()
            .filter(|s| s.tool == Tool::Claude)
            .find(|s| {
                s.agent.session_id().as_deref() == Some(id)
                    || s.transcript
                        .as_deref()
                        .and_then(|p| p.file_stem())
                        .and_then(|stem| stem.to_str())
                        == Some(id)
            }),
    };
    found.map(|s| s.agent.id.clone())
}

pub fn is_claude_job(agent: &Agent, job: &str) -> bool {
    Tool::of(&agent.id) == Some(Tool::Claude)
        && agent.node.is_none()
        && !crate::tools::requests::is_draft(&agent.id)
        && matches!(&agent.target, AgentTarget::Job(id) if id == job)
}

fn claude_job_rows<'a>(sessions: &'a [Session], job: &'a str) -> impl Iterator<Item = &'a Session> {
    sessions
        .iter()
        .filter(|s| s.tool == Tool::Claude && is_claude_job(&s.agent, job))
}

#[derive(Clone, Debug, PartialEq)]
pub enum PendingTarget {
    Session(SessionRef),
    ClaudeJob(String),
}

impl PendingTarget {
    pub fn wait_ms(&self) -> i64 {
        match self {
            Self::Session(_) => PendingSession::WAIT_MS,
            Self::ClaudeJob(_) => 30_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PendingSession {
    pub target: PendingTarget,
    loads_left: u8,
    expires_ms: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Pending {
    Found(String),
    Waiting,
    GaveUp,
}

impl PendingSession {
    pub const LOADS: u8 = 2;
    pub const WAIT_MS: i64 = 5_000;

    pub fn new(target: SessionRef, now_ms: i64) -> PendingSession {
        Self::for_target(PendingTarget::Session(target), now_ms)
    }

    pub fn for_target(target: PendingTarget, now_ms: i64) -> PendingSession {
        let expires_ms = now_ms.saturating_add(target.wait_ms());
        PendingSession {
            target,
            loads_left: Self::LOADS,
            expires_ms,
        }
    }

    pub fn wait_out_time(&mut self) {
        self.loads_left = u8::MAX;
    }

    pub fn after_load(&mut self, sessions: &[Session], now_ms: i64) -> Pending {
        if let PendingTarget::ClaudeJob(job) = &self.target {
            return match claude_job_rows(sessions, job).next() {
                Some(s) => Pending::Found(s.agent.id.clone()),
                None if now_ms >= self.expires_ms => Pending::GaveUp,
                None => Pending::Waiting,
            };
        }
        let state = self.after_timed(sessions, now_ms);
        if state != Pending::Waiting {
            return state;
        }
        self.loads_left = self.loads_left.saturating_sub(1);
        if self.loads_left == 0 {
            Pending::GaveUp
        } else {
            Pending::Waiting
        }
    }

    pub fn after_timed(&self, sessions: &[Session], now_ms: i64) -> Pending {
        let found = match &self.target {
            PendingTarget::Session(target) => row_for(sessions, target),
            PendingTarget::ClaudeJob(job) => {
                let mut rows = claude_job_rows(sessions, job).peekable();
                if rows.peek().is_some() {
                    return rows
                        .find(|s| s.agent.id != *job)
                        .map_or(Pending::Waiting, |s| Pending::Found(s.agent.id.clone()));
                }
                None
            }
        };
        if let Some(id) = found {
            return Pending::Found(id);
        }
        if now_ms >= self.expires_ms {
            Pending::GaveUp
        } else {
            Pending::Waiting
        }
    }
}

pub fn is_unstarted_draft(id: &str) -> bool {
    id.starts_with(crate::tools::requests::CODEX_DRAFT_PREFIX)
        || id.starts_with(crate::tools::requests::AGY_DRAFT_PREFIX)
}

fn unstarted(session: &Session) -> bool {
    is_unstarted_draft(&session.agent.id) && session.agent.group != AgentGroup::Working
}

fn draft_row(session: &Session, now_ms: i64) -> SidebarRow {
    let agent = &session.agent;
    let mut row = row(session, now_ms);
    row.name = if agent.project.is_empty() {
        agent.cwd.clone()
    } else {
        agent.project.clone()
    };
    row.status_line = t::chat::sheet_draft_not_started().to_owned();
    row
}

fn draft_section(sessions: &[Session], now_ms: i64) -> Option<Section> {
    let mut drafts: Vec<&Session> = sessions.iter().filter(|s| unstarted(s)).collect();
    drafts.sort_by_key(|s| std::cmp::Reverse(s.agent.since_ms));
    let rows: Vec<SidebarRow> = drafts.into_iter().map(|s| draft_row(s, now_ms)).collect();
    (!rows.is_empty()).then_some(Section { title: "", rows })
}

pub fn sections(sessions: &[Session], now_ms: i64) -> Vec<Section> {
    let groups = [
        AgentGroup::NeedsInput,
        AgentGroup::Working,
        AgentGroup::Completed,
    ]
    .into_iter()
    .filter_map(|group| {
        let rows: Vec<SidebarRow> = sessions
            .iter()
            .filter(|s| s.agent.group == group && !exited(s))
            .filter(|s| !super::bot_list::is_row(&s.agent.id))
            .filter(|s| !unstarted(s))
            .map(|s| row(s, now_ms))
            .collect();
        (!rows.is_empty()).then(|| Section {
            title: section_title(group),
            rows,
        })
    });
    draft_section(sessions, now_ms)
        .into_iter()
        .chain(groups)
        .chain(bot_section(sessions, now_ms))
        .collect()
}

fn bot_section(sessions: &[Session], now_ms: i64) -> Option<Section> {
    let rows: Vec<SidebarRow> = sessions
        .iter()
        .filter(|s| super::bot_list::is_row(&s.agent.id))
        .map(|s| row(s, now_ms))
        .collect();
    (!rows.is_empty()).then(|| Section {
        title: t::chat::bots(),
        rows,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct SidebarModel {
    pub sections: Vec<Section>,
    pub accounts: Vec<Option<RowAccount>>,
    pub selected: Option<String>,
    pub daemon_note: Option<&'static str>,
    pub daemon_held: Option<String>,
    pub completed: super::sidebar_completed::Completed,
}

impl SidebarModel {
    pub fn with_daemon_held(mut self, held: Option<String>) -> SidebarModel {
        self.daemon_held = held;
        self
    }
}

pub fn sidebar_model(
    sessions: &[Session],
    now_ms: i64,
    selected: Option<&str>,
    snapshot: &Snapshot,
    daemon_note: Option<&'static str>,
) -> SidebarModel {
    let sections = sections(sessions, now_ms);
    let accounts: Vec<Option<RowAccount>> = sections
        .iter()
        .flat_map(|s| &s.rows)
        .map(|r| {
            if !shows_account(&r.id, r.tool) {
                return None;
            }
            match r.tool {
                Tool::Notchling => r
                    .agent_account
                    .clone()
                    .map(|text| RowAccount { text, lane: false }),
                tool => row_account(tool, r.config_dir.as_deref(), snapshot),
            }
        })
        .collect();
    SidebarModel {
        sections,
        accounts,
        selected: selected.map(str::to_owned),
        daemon_note,
        daemon_held: None,
        completed: Default::default(),
    }
}

pub fn copyable_id(row_id: &str) -> Option<&str> {
    if crate::tools::requests::is_draft(row_id) {
        return None;
    }
    let foreign = |id: &str| {
        id.starts_with("codex:") || id.starts_with("agy:") || id.starts_with("notchling:")
    };
    let named = match row_id.split_once('/') {
        Some((node, id)) if notchling_cluster::NodeId::parse(node).is_some() && foreign(id) => id,
        _ => row_id,
    };
    let id = named
        .strip_prefix("codex:")
        .or_else(|| named.strip_prefix("agy:"))
        .or_else(|| named.strip_prefix("notchling:"))
        .unwrap_or(named);
    (!id.is_empty()).then_some(id)
}

fn exited(s: &Session) -> bool {
    s.agent.label == markers::EXITED
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use notchling_engine::sessions::{Agent, AgentTarget};

    pub(crate) fn session(
        id: &str,
        group: AgentGroup,
        detail: Option<&str>,
        tool: Tool,
    ) -> Session {
        Session {
            agent: Agent {
                id: id.into(),
                name: format!("name {id}"),
                project: "p".into(),
                cwd: "/w/p".into(),
                group,
                label: match group {
                    AgentGroup::NeedsInput => "Needs input".into(),
                    AgentGroup::Working => "Working".into(),
                    AgentGroup::Completed => "Idle".into(),
                },
                detail: detail.map(String::from),
                since_ms: 1_000_000_000_000 - 120_000,
                target: AgentTarget::Job(id.into()),
                suggested_reply: None,
                transcript_path: None,
                host: "Background".into(),
                headless: false,
                config_dir: None,
                command: None,
                resume_session_id: None,
                at_prompt: false,
                node: None,
                worktree_path: None,
                blocker: None,
            },
            tool,
            transcript: None,
        }
    }

    #[test]
    fn a_notchling_row_names_the_model_of_its_last_config() {
        use crate::testutil::Scratch;
        let s = Scratch::new("sidebar-notchling-config");
        let path = s.write(
            "a.jsonl",
            concat!(
                r#"{"t":"meta","id":"cc77aa11","cwd":"/w","endpoint":"proxy","model":"m-1","mode":"plan","ts":1}"#,
                "\n",
                r#"{"t":"user","text":"hi"}"#,
                "\n",
                r#"{"t":"config","model":"m-2"}"#,
                "\n"
            ),
        );
        let mut one = session(
            "notchling:cc77aa11",
            AgentGroup::Completed,
            None,
            Tool::Notchling,
        );
        one.agent.transcript_path = Some(path.to_string_lossy().into_owned());
        assert_eq!(agent_account(&one).as_deref(), Some("proxy \u{b7} m-2"));
        let mut other = one.clone();
        other.tool = Tool::Codex;
        assert_eq!(agent_account(&other), None);
    }

    #[test]
    fn copy_session_id_gives_the_tools_own_id() {
        let claude = "be50d36a-4348-4ba6-ab58-96959399a893";
        assert_eq!(copyable_id(claude), Some(claude));
        assert_eq!(copyable_id("codex:019a-77"), Some("019a-77"));
        assert_eq!(copyable_id("agy:c0ffee"), Some("c0ffee"));
        assert_eq!(copyable_id("codex-new:1234"), None);
        assert_eq!(copyable_id("agy-new:1234"), None);
        assert_eq!(copyable_id("claude-new:6ce4c19c"), None);
        assert_eq!(copyable_id("codex:"), None);
        assert_eq!(
            copyable_id("00000000000000a1/codex:019a-77"),
            Some("019a-77")
        );
        let qualified = "00000000000000a1/aa11bb22";
        assert_eq!(copyable_id(qualified), Some(qualified));
        assert_eq!(copyable_id("notchling:5a1b0001"), Some("5a1b0001"));
        assert_eq!(
            copyable_id("00000000000000a1/notchling:5a1b0001"),
            Some("5a1b0001")
        );
        assert_eq!(copyable_id("notchling-new:u1"), None);
    }

    #[test]
    fn a_claude_session_that_exited_is_not_listed() {
        let mut gone = session("gone", AgentGroup::Completed, None, Tool::Claude);
        gone.agent.label = "Exited".into();
        let sessions = vec![
            gone,
            session("idle", AgentGroup::Completed, None, Tool::Claude),
        ];
        let sections = sections(&sessions, 1_000_000_000_000);
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].rows.len(), 1);
        assert_eq!(sections[0].rows[0].status_line, "Idle");
        let mut only = session("x", AgentGroup::Completed, None, Tool::Claude);
        only.agent.label = "Exited".into();
        assert!(super::sections(&[only], 1_000_000_000_000).is_empty());
    }

    #[test]
    fn sections_follow_group_order_and_skip_empty_groups() {
        let sessions = vec![
            session("a", AgentGroup::Completed, None, Tool::Claude),
            session(
                "b",
                AgentGroup::NeedsInput,
                Some("answer: Which?"),
                Tool::Claude,
            ),
            session("c", AgentGroup::Completed, None, Tool::Codex),
        ];
        let sections = sections(&sessions, 1_000_000_000_000);
        assert_eq!(
            sections.iter().map(|s| s.title).collect::<Vec<_>>(),
            ["Needs input", "Done"]
        );
        assert_eq!(sections[0].rows[0].status_line, "answer: Which?");
        assert_eq!(sections[0].rows[0].status, Status::Needs);
        assert_eq!(sections[1].rows[0].status_line, "Idle");
        assert_eq!(sections[1].rows[0].age, "2m");
        assert_eq!(sections[1].rows[1].tool, Tool::Codex);
    }

    fn accounts() -> Snapshot {
        use crate::accounts::wire::{
            ClaudeAccount, ClaudeList, Lane, Provider, ProviderAccount, ProviderList,
        };
        let provider = |id: &str, email: &str| Provider {
            id: id.into(),
            active_id: Some("x1".into()),
            accounts: vec![ProviderAccount {
                id: "x1".into(),
                email: email.into(),
                ..ProviderAccount::default()
            }],
            ..Provider::default()
        };
        Snapshot {
            claude: ClaudeList {
                logins: Default::default(),
                on: true,
                active: Some("a1".into()),
                accounts: vec![ClaudeAccount {
                    id: "a1".into(),
                    email: "me@example.com".into(),
                    ..ClaudeAccount::default()
                }],
            },
            lanes: vec![
                Lane {
                    name: "night".into(),
                    path: "/lanes/night".into(),
                    account_id: Some("a2".into()),
                    email: Some("ops@example.com".into()),
                },
                Lane {
                    name: "bare".into(),
                    path: "/lanes/bare".into(),
                    account_id: None,
                    email: None,
                },
            ],
            providers: ProviderList {
                accounts_on: true,
                providers: vec![
                    provider("codex", "cx@example.com"),
                    provider("antigravity", "ag@example.com"),
                ],
                syncing: false,
            },
            ..Snapshot::default()
        }
    }

    fn account(tool: Tool, dir: Option<&str>, s: &Snapshot) -> Option<(String, bool)> {
        row_account(tool, dir, s).map(|a| (a.text, a.lane))
    }

    #[test]
    fn a_claude_row_names_its_lane_or_the_main_login() {
        let s = accounts();
        assert_eq!(
            account(Tool::Claude, None, &s),
            Some(("me@example.com".into(), false))
        );
        assert_eq!(
            account(Tool::Claude, Some("/lanes/night"), &s),
            Some(("ops@example.com".into(), true))
        );
        assert_eq!(
            account(Tool::Claude, Some("/lanes/bare"), &s),
            Some(("bare".into(), true))
        );
    }

    #[test]
    fn a_claude_row_in_a_folder_no_lane_names_has_no_account() {
        assert_eq!(account(Tool::Claude, Some("/elsewhere"), &accounts()), None);
    }

    #[test]
    fn nobody_signed_in_or_no_daemon_says_nothing() {
        assert_eq!(account(Tool::Claude, None, &Snapshot::default()), None);
        assert_eq!(account(Tool::Codex, None, &Snapshot::default()), None);
        let mut s = accounts();
        s.claude.active = None;
        assert_eq!(account(Tool::Claude, None, &s), None);
        s.claude.active = Some("gone".into());
        assert_eq!(account(Tool::Claude, None, &s), None);
    }

    #[test]
    fn codex_and_antigravity_rows_name_their_active_account() {
        let s = accounts();
        assert_eq!(
            account(Tool::Codex, None, &s),
            Some(("cx@example.com".into(), false))
        );
        assert_eq!(
            account(Tool::Antigravity, None, &s),
            Some(("ag@example.com".into(), false))
        );
        let mut s = s;
        s.providers.providers[0].active_id = None;
        assert_eq!(account(Tool::Codex, None, &s), None);
        s.providers.providers[1].accounts[0].email.clear();
        assert_eq!(account(Tool::Antigravity, None, &s), None);
    }

    #[test]
    fn a_row_keeps_its_lane_folder() {
        let mut lane = session("l", AgentGroup::Working, None, Tool::Claude);
        lane.agent.config_dir = Some("/lanes/night".into());
        let sections = sections(&[lane], 0);
        assert_eq!(
            sections[0].rows[0].config_dir.as_deref(),
            Some("/lanes/night")
        );
    }

    #[test]
    fn an_open_draft_is_the_first_row_until_its_session_starts() {
        let now = 1_000_000_000_000;
        for (draft_id, real_id, tool) in [
            ("codex-new:7", "codex:019a-new", Tool::Codex),
            ("agy-new:8", "agy:new-1", Tool::Antigravity),
        ] {
            let mut draft = session(draft_id, AgentGroup::Completed, None, tool);
            draft.agent.project = "api".into();
            let open = vec![
                session("a", AgentGroup::Working, None, Tool::Claude),
                session("b", AgentGroup::Completed, None, Tool::Codex),
                draft,
            ];
            let rows: Vec<SidebarRow> = sections(&open, now)
                .into_iter()
                .flat_map(|s| s.rows)
                .collect();
            assert_eq!(rows.len(), 3, "{draft_id}");
            assert_eq!(rows[0].id, draft_id);
            assert_eq!(rows[0].name, "api");
            assert_eq!(rows[0].tool, tool);
            assert_eq!(rows[0].status_line, t::chat::sheet_draft_not_started());
            assert_eq!(sections(&open, now)[0].title, "");
            let started = vec![
                session("a", AgentGroup::Working, None, Tool::Claude),
                session("b", AgentGroup::Completed, None, Tool::Codex),
                session(real_id, AgentGroup::Working, None, tool),
            ];
            let ids: Vec<String> = sections(&started, now)
                .into_iter()
                .flat_map(|s| s.rows)
                .map(|r| r.id)
                .filter(|id| id == draft_id || id == real_id)
                .collect();
            assert_eq!(ids, [real_id], "{draft_id}");
        }
    }

    #[test]
    fn no_sessions_no_sections() {
        assert!(sections(&[], 0).is_empty());
    }

    fn target(tool: SessionTool, id: &str) -> SessionRef {
        SessionRef {
            tool,
            session_id: id.into(),
        }
    }

    #[test]
    fn a_started_job_follows_its_named_row() {
        let target = PendingTarget::ClaudeJob("6ce4c19c".into());
        let expires = 1_000 + target.wait_ms();
        let pending = PendingSession::for_target(target, 1_000);
        let other = session("6220cc2b", AgentGroup::Completed, None, Tool::Claude);
        assert_eq!(
            pending.after_timed(std::slice::from_ref(&other), 2_000),
            Pending::Waiting
        );
        let mut started = session("6ce4c19c", AgentGroup::Completed, None, Tool::Claude);
        assert_eq!(
            pending
                .clone()
                .after_load(std::slice::from_ref(&started), 2_000),
            Pending::Found("6ce4c19c".into())
        );
        assert_eq!(
            pending.after_timed(std::slice::from_ref(&started), expires),
            Pending::Waiting
        );
        started.agent.id = "be50d36a-4348-4ba6-ab58-96959399a893".into();
        assert_eq!(
            pending.after_timed(&[other.clone(), started], 3_000),
            Pending::Found("be50d36a-4348-4ba6-ab58-96959399a893".into())
        );
        let codex = session("6ce4c19c", AgentGroup::Completed, None, Tool::Codex);
        assert_eq!(pending.after_timed(&[codex], expires), Pending::GaveUp);
        assert_eq!(pending.after_timed(&[other], expires), Pending::GaveUp);
    }

    #[test]
    fn a_search_hit_finds_its_sidebar_row() {
        let mut by_transcript = session("job-1", AgentGroup::Working, None, Tool::Claude);
        by_transcript.transcript = Some("/claude/projects/-w-p/3f1c2a9e.jsonl".into());
        let mut resumed = session("job-2", AgentGroup::Completed, None, Tool::Claude);
        resumed.agent.target = AgentTarget::Resume {
            session_id: "7c1e".into(),
            cwd: "/w/p".into(),
        };
        let codex = session("codex:0199a1b2", AgentGroup::Completed, None, Tool::Codex);
        let agy = session(
            "agy:d674-13c2",
            AgentGroup::Completed,
            None,
            Tool::Antigravity,
        );
        let sessions = vec![by_transcript, resumed, codex, agy];
        assert_eq!(
            row_for(&sessions, &target(SessionTool::Claude, "3f1c2a9e")).as_deref(),
            Some("job-1"),
            "the transcript's stem"
        );
        assert_eq!(
            row_for(&sessions, &target(SessionTool::Claude, "7c1e")).as_deref(),
            Some("job-2"),
            "a resume target's id"
        );
        assert_eq!(
            row_for(&sessions, &target(SessionTool::Codex, "0199a1b2")).as_deref(),
            Some("codex:0199a1b2")
        );
        assert_eq!(
            row_for(&sessions, &target(SessionTool::Codex, "3f1c2a9e")),
            None
        );
        assert_eq!(
            row_for(&sessions, &target(SessionTool::Claude, "nope")),
            None
        );
        assert_eq!(
            row_for(&sessions, &target(SessionTool::Antigravity, "d674-13c2")).as_deref(),
            Some("agy:d674-13c2")
        );
        assert_eq!(
            row_for(&sessions, &target(SessionTool::Antigravity, "x")),
            None
        );
    }

    fn codex_target(id: &str) -> SessionRef {
        SessionRef {
            tool: SessionTool::Codex,
            session_id: id.into(),
        }
    }

    #[test]
    fn a_session_asked_for_is_selected_when_a_load_lists_it() {
        let mut pending = PendingSession::new(codex_target("x"), 1_000);
        let rows = vec![session("codex:x", AgentGroup::Completed, None, Tool::Codex)];
        assert_eq!(
            pending.after_load(&rows, 1_100),
            Pending::Found("codex:x".into())
        );
    }

    #[test]
    fn a_session_that_never_turns_up_is_given_up_on_after_a_couple_of_loads() {
        let mut pending = PendingSession::new(codex_target("x"), 1_000);
        let other = vec![session("codex:y", AgentGroup::Completed, None, Tool::Codex)];
        assert_eq!(pending.after_load(&other, 1_050), Pending::Waiting);
        assert_eq!(pending.after_load(&other, 1_200), Pending::GaveUp);
    }

    #[test]
    fn a_session_is_given_up_on_after_a_few_seconds_whatever_the_loads() {
        let mut pending = PendingSession::new(codex_target("x"), 1_000);
        assert_eq!(
            pending.after_load(&[], 1_000 + PendingSession::WAIT_MS),
            Pending::GaveUp
        );
    }

    fn model(sessions: &[Session], selected: Option<&str>, snapshot: &Snapshot) -> SidebarModel {
        sidebar_model(sessions, 1_000_000_000_000, selected, snapshot, None)
    }

    fn two() -> Vec<Session> {
        vec![
            session("a", AgentGroup::Working, None, Tool::Claude),
            session("b", AgentGroup::Completed, None, Tool::Codex),
        ]
    }

    #[test]
    fn the_model_is_equal_when_nothing_shown_changed() {
        let (sessions, snapshot) = (two(), accounts());
        let before = model(&sessions, Some("a"), &snapshot);
        assert_eq!(before, model(&sessions, Some("a"), &snapshot));
        let later = sidebar_model(
            &sessions,
            1_000_000_000_000 + 5_000,
            Some("a"),
            &snapshot,
            None,
        );
        assert_eq!(before, later);
    }

    #[test]
    fn a_new_age_or_status_changes_the_model() {
        let (mut sessions, snapshot) = (two(), accounts());
        let before = model(&sessions, None, &snapshot);
        let older = sidebar_model(
            &sessions,
            1_000_000_000_000 + 120_000,
            None,
            &snapshot,
            None,
        );
        assert_ne!(before, older, "the age 2m became 4m");
        sessions[0].agent.group = AgentGroup::NeedsInput;
        assert_ne!(before, model(&sessions, None, &snapshot));
        let mut with_note = model(&sessions, None, &snapshot);
        assert_eq!(with_note.daemon_note, None);
        with_note.daemon_note = Some("Daemon not running");
        assert_ne!(with_note, model(&sessions, None, &snapshot));
    }

    #[test]
    fn a_changed_row_account_changes_the_model() {
        let sessions = vec![session("a", AgentGroup::Working, None, Tool::Claude)];
        let mut snapshot = accounts();
        let before = model(&sessions, None, &snapshot);
        assert_eq!(
            before.accounts,
            [Some(RowAccount {
                text: "me@example.com".into(),
                lane: false
            })]
        );
        snapshot.claude.accounts[0].email = "other@example.com".into();
        assert_ne!(before, model(&sessions, None, &snapshot));
        snapshot.claude.active = None;
        assert_eq!(model(&sessions, None, &snapshot).accounts, [None]);
    }

    #[test]
    fn selecting_another_row_changes_the_model() {
        let (sessions, snapshot) = (two(), accounts());
        assert_ne!(
            model(&sessions, Some("a"), &snapshot),
            model(&sessions, Some("b"), &snapshot)
        );
        assert_ne!(
            model(&sessions, None, &snapshot),
            model(&sessions, Some("a"), &snapshot)
        );
    }
}
