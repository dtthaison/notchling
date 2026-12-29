use notchling_locale as t;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use notchling_engine::accounts::codex::store::lane_away::{away_rollouts, lane_root};
use notchling_engine::contract::subagents::{ClaudeProjects, Roots as SubagentRoots, SessionRef};
use notchling_engine::contract::{Registry, Tool as ContractTool};
use notchling_engine::delegate::record::Delegation;
use notchling_engine::sessions::history;
use notchling_engine::sessions::{Agent, Monitor, Probes, Roots};
use notchling_engine::settings::KeepFinished;
use notchling_engine::transcript::model::Conversation;
use notchling_engine::transcript::subagents::Subagent;
use notchling_engine::transcript::{agent, codex, conversation};
use notchling_platform::paths;

use super::codex_list;
use super::markers;
use crate::notch::source::{
    DataRoot as NotchRoot, Source, ANTIGRAVITY_DIR, APP_DIR, DATA_ROOT_ENV,
};
use crate::session_source::Others;
use crate::tools::foreign::AgyList;
use crate::tools::requests::RowTool;
use crate::transcripts::Locator;

pub use super::loader::{Loaded, Loader};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Claude,
    Codex,
    Antigravity,
    Notchling,
}

impl Tool {
    pub fn of(row_id: &str) -> Option<Tool> {
        RowTool::of(row_id).map(|tool| match tool {
            RowTool::Claude => Tool::Claude,
            RowTool::Codex => Tool::Codex,
            RowTool::Agy => Tool::Antigravity,
            RowTool::Notchling => Tool::Notchling,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Tool::Claude => markers::TOOL_CLAUDE_CODE,
            Tool::Codex => markers::TOOL_CODEX,
            Tool::Antigravity => markers::TOOL_ANTIGRAVITY,
            Tool::Notchling => markers::TOOL_NOTCHLING,
        }
    }

    pub fn contract(self) -> ContractTool {
        match self {
            Tool::Claude => ContractTool::Claude,
            Tool::Codex => ContractTool::Codex,
            Tool::Antigravity => ContractTool::Antigravity,
            Tool::Notchling => ContractTool::Notchling,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Tool::Claude => t::chat::tool_claude_code(),
            Tool::Codex => t::chat::tool_codex(),
            Tool::Antigravity => t::chat::tool_antigravity(),
            Tool::Notchling => t::chat::tool_notchling_agent(),
        }
    }
}

fn distinct_folders(folders: Vec<PathBuf>) -> Vec<PathBuf> {
    let keyed: Vec<(PathBuf, PathBuf)> = folders
        .into_iter()
        .map(|f| (std::fs::canonicalize(&f).unwrap_or_else(|_| f.clone()), f))
        .collect();
    keyed
        .iter()
        .enumerate()
        .filter(|(i, (path, _))| {
            !keyed.iter().enumerate().any(|(j, (other, _))| {
                j != *i && path.starts_with(other) && (path != other || j < *i)
            })
        })
        .map(|(_, (_, folder))| folder.clone())
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub agent: Agent,
    pub tool: Tool,
    pub transcript: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataRoot {
    pub claude_dir: PathBuf,
    pub data_dir: PathBuf,
    pub codex_dir: PathBuf,
    pub antigravity_dir: PathBuf,
    pub home: PathBuf,
    pub fixture: Option<PathBuf>,
}

impl DataRoot {
    pub fn real() -> Option<DataRoot> {
        let home = paths::home()?;
        Some(DataRoot {
            claude_dir: home.join(".claude"),
            data_dir: paths::data_dir()?,
            codex_dir: home.join(".codex"),
            antigravity_dir: home.join(ANTIGRAVITY_DIR),
            home,
            fixture: None,
        })
    }

    pub fn fixture(root: &Path) -> DataRoot {
        DataRoot {
            claude_dir: root.join("claude"),
            data_dir: root.join("notchling"),
            codex_dir: root.join("codex"),
            antigravity_dir: root.join("antigravity-cli"),
            home: root.to_path_buf(),
            fixture: Some(root.to_path_buf()),
        }
    }

    pub fn task_tmp(&self) -> PathBuf {
        match &self.fixture {
            Some(root) => root.join("tmp"),
            None => PathBuf::from("/tmp"),
        }
    }

    pub fn app_dir(&self) -> PathBuf {
        self.data_dir.join(APP_DIR)
    }

    pub fn new_agy_list(&self) -> AgyList {
        AgyList::shared(
            self.antigravity_dir.clone(),
            self.app_dir().join("antigravity"),
        )
        .keeping_removals_in(self.data_dir.clone())
    }

    pub fn from_env() -> Option<DataRoot> {
        DataRoot::named(None, std::env::var_os(DATA_ROOT_ENV).as_deref())
    }

    fn named(data_root: Option<&Path>, env: Option<&OsStr>) -> Option<DataRoot> {
        let dir = match data_root {
            Some(dir) => dir.to_path_buf(),
            None => PathBuf::from(env.filter(|v| !v.is_empty())?),
        };
        Some(DataRoot::fixture(&dir))
    }

    pub fn for_render(data_root: Option<&Path>) -> DataRoot {
        DataRoot::named(data_root, std::env::var_os(DATA_ROOT_ENV).as_deref()).unwrap_or_else(
            || DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat")),
        )
    }

    pub fn for_run(data_root: Option<&Path>) -> Option<DataRoot> {
        DataRoot::resolve_run(
            data_root,
            std::env::var_os(DATA_ROOT_ENV).as_deref(),
            DataRoot::real,
        )
    }

    fn resolve_run(
        data_root: Option<&Path>,
        env: Option<&OsStr>,
        real: impl FnOnce() -> Option<DataRoot>,
    ) -> Option<DataRoot> {
        DataRoot::named(data_root, env).or_else(real)
    }

    pub fn notch_source(&self) -> Source {
        let root = NotchRoot {
            claude_dir: self.claude_dir.clone(),
            data_dir: self.data_dir.clone(),
            codex_dir: self.codex_dir.clone(),
            antigravity_dir: self.antigravity_dir.clone(),
            fixture: self.fixture.clone(),
        };
        match self.fixture {
            Some(_) => Source::keeping_everything(root),
            None => Source::new(root),
        }
    }

    pub fn roots(&self) -> Roots {
        Roots {
            main_dir: self.claude_dir.clone(),
            lanes_file: self.data_dir.join("lanes.json"),
        }
    }

    pub fn history_sources(&self) -> Vec<history::Source> {
        let mut out = history::sources(&self.roots());
        out.push(history::Source::codex(self.codex_dir.join("sessions")));
        out.push(history::Source::notchling(
            notchling_engine::tools::notchling_agent::list::sessions_dir(
                &super::notchling_list::home(&self.data_dir, self.fixture.is_some()),
            ),
        ));
        out
    }

    pub fn watch_folders(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for config in notchling_engine::sessions::config_dirs(&self.roots()) {
            out.push(config.dir.join("jobs"));
            out.push(config.dir.join("sessions"));
            out.push(config.dir.join("projects"));
        }
        out.push(self.codex_dir.join("sessions"));
        out.push(
            notchling_engine::tools::notchling_agent::list::sessions_dir(
                &super::notchling_list::home(&self.data_dir, self.fixture.is_some()),
            ),
        );
        distinct_folders(out)
    }

    pub fn projects_dir(&self) -> PathBuf {
        self.claude_dir.join("projects")
    }

    pub fn completed_window_ms(&self) -> i64 {
        if self.fixture.is_some() {
            i64::MAX / 4
        } else {
            KeepFinished::window_ms_in(&self.data_dir)
        }
    }

    pub fn new_monitor(&self) -> Monitor {
        let mut monitor = Monitor::default();
        monitor.completed_window_ms = self.completed_window_ms();
        monitor
    }

    pub fn new_locator(&self) -> Locator {
        Locator::new(self.fixture.clone())
    }

    pub fn sessions(&self, now_ms: i64) -> Vec<Session> {
        self.sessions_with(&mut self.new_monitor(), &mut self.new_locator(), now_ms)
    }

    pub fn sessions_with(
        &self,
        monitor: &mut Monitor,
        locator: &mut Locator,
        now_ms: i64,
    ) -> Vec<Session> {
        self.sessions_from(
            monitor,
            locator,
            &mut self.new_agy_list(),
            None,
            None,
            now_ms,
        )
    }

    pub fn sessions_from(
        &self,
        monitor: &mut Monitor,
        locator: &mut Locator,
        agy: &mut AgyList,
        claude: Option<Vec<Agent>>,
        others: Option<&Others>,
        now_ms: i64,
    ) -> Vec<Session> {
        let mut agents = match claude {
            Some(agents) => agents,
            None => {
                if self.fixture.is_none() {
                    if let Some(keep) = KeepFinished::read(&self.data_dir) {
                        monitor.completed_window_ms = keep.window_ms();
                    }
                }
                monitor.poll(&self.roots(), &Probes::from_proc(), now_ms)
            }
        };
        agents.retain(|agent| Tool::of(&agent.id).is_some());
        let projects = self.projects_dir();
        let mut out: Vec<Session> = agents
            .iter()
            .map(|agent| Session {
                transcript: locator.find(agent, &projects, now_ms),
                agent: agent.clone(),
                tool: Tool::Claude,
            })
            .collect();
        locator.retain(&agents);
        match others {
            Some(others) => out.extend(listed_sessions(others)),
            None => out.extend(self.other_tool_sessions(agy, now_ms)),
        }
        out.extend(
            super::bot_list::rows(&self.data_dir, now_ms)
                .into_iter()
                .map(|(agent, path)| Session {
                    agent,
                    tool: Tool::Notchling,
                    transcript: Some(path),
                }),
        );
        out.sort_by(|a, b| {
            a.agent
                .group
                .cmp(&b.agent.group)
                .then(b.agent.since_ms.cmp(&a.agent.since_ms))
                .then(a.agent.id.cmp(&b.agent.id))
        });
        out
    }

    fn other_tool_sessions(&self, agy: &mut AgyList, now_ms: i64) -> Vec<Session> {
        let mut out = Vec::new();
        let days = self.fixture.is_none().then_some(14);
        let hidden = super::delegated::hidden_in(&self.data_dir);
        let rollouts = codex_list::rollouts_skipping(
            &self.codex_dir.join("sessions"),
            days,
            now_ms,
            30,
            &hidden,
        );
        for path in rollouts.shown.into_iter().chain(rollouts.skipped) {
            if let Some(agent) = codex_list::session(&path) {
                out.push(Session {
                    agent,
                    tool: Tool::Codex,
                    transcript: Some(path),
                });
            }
        }
        self.add_codex_away(&mut out);
        out.extend(agy.rows(now_ms).into_iter().map(|agent| Session {
            agent,
            tool: Tool::Antigravity,
            transcript: None,
        }));
        out.extend(
            super::notchling_list::rows(&self.data_dir, self.fixture.is_some(), now_ms)
                .into_iter()
                .map(|agent| Session {
                    transcript: agent.transcript_path.as_ref().map(PathBuf::from),
                    agent,
                    tool: Tool::Notchling,
                }),
        );
        out
    }

    fn accounts_dir(&self) -> PathBuf {
        self.data_dir.join("daemon").join("accounts")
    }

    pub fn left_its_lane(&self, file: &Path) -> bool {
        file.starts_with(lane_root(&self.accounts_dir())) && !file.is_file()
    }

    fn add_codex_away(&self, out: &mut Vec<Session>) {
        let state = self.accounts_dir();
        let shared = self.codex_dir.join("sessions");
        for away in away_rollouts(&self.data_dir, &state, &shared) {
            let mut places = away.places();
            let row = places.find_map(|path| Some((codex_list::session(path)?, path)));
            let Some((agent, path)) = row else {
                continue;
            };
            if out.iter().all(|s| s.agent.id != agent.id) {
                out.push(Session {
                    agent,
                    tool: Tool::Codex,
                    transcript: Some(path.to_path_buf()),
                });
            }
        }
    }

    pub fn conversation_shared(&self, session: &Session) -> Arc<Conversation> {
        let Some(path) = &session.transcript else {
            return Arc::default();
        };
        if super::remote::is_shell(&session.agent) {
            return super::remote::shell_conversation_shared(path);
        }
        if super::bot_list::is_row(&session.agent.id) {
            return super::bot_list::conversation(&session.agent.id, path, session.agent.since_ms);
        }
        let path = path.to_string_lossy();
        match session.tool {
            Tool::Claude => super::cleared::with_model(
                &path,
                &session.agent.name,
                conversation::read_shared(&path),
            ),
            Tool::Codex => codex::read_shared(&path),
            Tool::Notchling => agent::read_shared(&path),
            Tool::Antigravity => Arc::default(),
        }
    }

    pub fn conversation(&self, session: &Session) -> Conversation {
        (*self.conversation_shared(session)).clone()
    }

    pub fn delegations(&self) -> Arc<Vec<Delegation>> {
        super::delegated::read(&self.data_dir)
    }

    pub fn subagent_roots(&self) -> SubagentRoots {
        SubagentRoots {
            codex_sessions: self.codex_dir.join("sessions"),
            antigravity: self.antigravity_dir.clone(),
            antigravity_copy: self.app_dir().join("antigravity"),
            delegations: super::delegated::folder(&self.data_dir),
            claude_projects: ClaudeProjects::distinct(
                notchling_engine::sessions::config_dirs(&self.roots())
                    .into_iter()
                    .map(|config| {
                        ClaudeProjects::new(
                            config.dir.join("projects"),
                            config.lane.as_ref().map(|lane| lane.email.as_str()),
                        )
                    })
                    .collect(),
            ),
        }
    }

    pub fn subagents(
        &self,
        session: &Session,
        conversation: &Conversation,
        _delegations: &[Delegation],
        now_secs: f64,
    ) -> Vec<Subagent> {
        self.subagents_in(&Registry::standard(), session, conversation, now_secs)
    }

    pub fn subagents_in(
        &self,
        registry: &Registry,
        session: &Session,
        conversation: &Conversation,
        now_secs: f64,
    ) -> Vec<Subagent> {
        let top = SessionRef {
            id: session.agent.id.clone(),
            tool: session.tool.contract(),
            transcript: session.transcript.clone(),
            name: session.agent.name.clone(),
            finished: Arc::new(conversation.finished_agents.clone()),
            session: session.agent.id.clone(),
        };
        registry.subagents(&top, &self.subagent_roots(), now_secs)
    }
}

fn listed_sessions(others: &Others) -> impl Iterator<Item = Session> + '_ {
    others
        .rows
        .iter()
        .chain(others.delegated.iter())
        .filter_map(|agent| {
            let tool = Tool::of(&agent.id)?;
            Some(Session {
                transcript: agent.transcript_path.as_ref().map(PathBuf::from),
                agent: agent.clone(),
                tool,
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_root_layout_is_the_notch_convention() {
        let root = DataRoot::fixture(Path::new("/f"));
        assert_eq!(root.claude_dir, PathBuf::from("/f/claude"));
        assert_eq!(root.roots().main_dir, PathBuf::from("/f/claude"));
        assert_eq!(
            root.roots().lanes_file,
            PathBuf::from("/f/notchling/lanes.json")
        );
        assert_eq!(root.projects_dir(), PathBuf::from("/f/claude/projects"));
        let folders = root.watch_folders();
        assert!(folders.contains(&PathBuf::from("/f/claude/projects")));
        assert!(folders.contains(&PathBuf::from("/f/codex/sessions")));
    }

    #[test]
    fn antigravity_is_copied_into_the_apps_own_folder_and_read_once_for_chat_and_the_notch() {
        let root = DataRoot::fixture(Path::new("/f"));
        let list = root.new_agy_list();
        assert_eq!(list.copy_dir, PathBuf::from("/f/notchling/app/antigravity"));
        assert_eq!(
            list.copy_dir,
            NotchRoot::fixture(Path::new("/f")).antigravity_copy_dir()
        );
        let notch = root.notch_source();
        assert!(notch.agy_list().is_same_list(&list));
        assert!(Loader::new(root).agy_list().is_same_list(&list));
    }

    #[test]
    fn real_root_leaves_paths_alone() {
        let root = DataRoot {
            claude_dir: "/Users/me/.claude".into(),
            data_dir: "/Users/me/Library/Application Support/Notchling".into(),
            codex_dir: "/Users/me/.codex".into(),
            antigravity_dir: "/Users/me/.gemini/antigravity-cli".into(),
            home: "/Users/me".into(),
            fixture: None,
        };
        assert_eq!(
            root.projects_dir(),
            PathBuf::from("/Users/me/.claude/projects")
        );
        assert_eq!(root.new_monitor().completed_window_ms, 24 * 3600 * 1000);
        assert!(
            DataRoot::fixture(Path::new("/f"))
                .new_monitor()
                .completed_window_ms
                > 1 << 50
        );
    }

    #[cfg(unix)]
    #[test]
    fn lanes_share_one_projects_folder_so_it_is_watched_once() {
        use crate::testutil::Scratch;
        let s = Scratch::new("watch-lanes");
        let main = s.dir("claude");
        for sub in ["jobs", "sessions", "projects"] {
            s.dir(&format!("claude/{sub}"));
        }
        let lane = s.dir("lanes/work");
        s.dir("lanes/work/jobs");
        s.dir("lanes/work/sessions");
        std::os::unix::fs::symlink(main.join("projects"), lane.join("projects")).unwrap();
        s.write(
            "notchling/lanes.json",
            &format!(
                r#"[{{"name":"work","path":{:?},"accountID":"a1","email":"w@example.com"}}]"#,
                lane.to_string_lossy()
            ),
        );

        let folders = DataRoot::fixture(s.path()).watch_folders();
        let projects = std::fs::canonicalize(main.join("projects")).unwrap();
        let hits = folders
            .iter()
            .filter(|f| std::fs::canonicalize(f).ok().as_ref() == Some(&projects))
            .count();
        assert_eq!(hits, 1, "{folders:?}");
        assert!(folders.contains(&lane.join("jobs")), "{folders:?}");
        assert!(folders.contains(&lane.join("sessions")), "{folders:?}");
        assert!(folders.contains(&main.join("jobs")), "{folders:?}");
    }

    #[test]
    fn a_notchling_agent_row_is_its_own_tool() {
        assert_eq!(Tool::of("notchling:abc123"), Some(Tool::Notchling));
        assert_eq!(Tool::of("notchling-new:77"), Some(Tool::Notchling));
        assert_eq!(
            Tool::of("00000000000000a1/notchling:abc123"),
            Some(Tool::Notchling)
        );
        assert_eq!(Tool::of("codex:abc"), Some(Tool::Codex));
        assert_eq!(Tool::of("abc123"), Some(Tool::Claude));
        assert_eq!(Tool::Notchling.name(), markers::TOOL_NOTCHLING);
    }

    #[test]
    fn a_notchling_agent_session_in_the_data_folder_is_listed_with_its_transcript() {
        use crate::testutil::Scratch;
        let s = Scratch::new("chat-notchling-agent-list");
        let path = s.write(
            "notchling/agent/sessions/2026/12/05/cc77aa11.jsonl",
            concat!(
                r#"{"t":"meta","id":"cc77aa11","cwd":"/tmp/work","endpoint":"proxy","model":"m-1","mode":"plan","ts":1}"#,
                "\n",
                r#"{"t":"user","text":"hello there"}"#,
                "\n"
            ),
        );
        let root = DataRoot::fixture(s.path());
        let sessions = root.sessions_from(
            &mut root.new_monitor(),
            &mut root.new_locator(),
            &mut root.new_agy_list(),
            Some(Vec::new()),
            None,
            1_796_000_000_000,
        );
        let row = sessions
            .iter()
            .find(|row| row.tool == Tool::Notchling)
            .expect("the agent session is listed");
        assert_eq!(row.agent.id, "notchling:cc77aa11");
        assert_eq!(row.transcript.as_deref(), Some(path.as_path()));
        assert_eq!(sessions.len(), 1);
        assert!(root
            .watch_folders()
            .contains(&s.path().join("notchling/agent/sessions")));
    }

    #[test]
    fn a_folder_inside_another_watched_folder_is_dropped() {
        let folders = vec![
            PathBuf::from("/nowhere/a"),
            PathBuf::from("/nowhere/a/b"),
            PathBuf::from("/nowhere/c"),
            PathBuf::from("/nowhere/c"),
        ];
        assert_eq!(
            distinct_folders(folders),
            [PathBuf::from("/nowhere/a"), PathBuf::from("/nowhere/c")]
        );
    }

    fn real_stand_in() -> Option<DataRoot> {
        Some(DataRoot {
            claude_dir: "/Users/me/.claude".into(),
            data_dir: "/Users/me/Library/Application Support/Notchling".into(),
            codex_dir: "/Users/me/.codex".into(),
            antigravity_dir: "/Users/me/.gemini/antigravity-cli".into(),
            home: "/Users/me".into(),
            fixture: None,
        })
    }

    #[test]
    fn the_running_app_reads_the_argument_then_the_environment_then_the_real_folders() {
        let env = std::ffi::OsString::from("/from-env");
        let arg = Path::new("/from-arg");
        let picked = DataRoot::resolve_run(Some(arg), Some(&env), real_stand_in);
        assert_eq!(
            picked.unwrap().claude_dir,
            PathBuf::from("/from-arg/claude")
        );
        let picked = DataRoot::resolve_run(None, Some(&env), real_stand_in);
        assert_eq!(
            picked.unwrap().claude_dir,
            PathBuf::from("/from-env/claude")
        );
        let empty = std::ffi::OsString::new();
        let picked = DataRoot::resolve_run(None, Some(&empty), real_stand_in).unwrap();
        assert_eq!(picked.fixture, None, "an empty variable names nothing");
        let picked = DataRoot::resolve_run(None, None, real_stand_in).unwrap();
        assert_eq!(picked.claude_dir, PathBuf::from("/Users/me/.claude"));
        assert_eq!(DataRoot::resolve_run(None, None, || None), None);
    }

    #[test]
    fn the_notch_reads_the_same_root_chat_does() {
        let fixture = DataRoot::fixture(Path::new("/f"));
        let source = fixture.notch_source();
        assert_eq!(source.root.claude_dir, PathBuf::from("/f/claude"));
        assert_eq!(source.root.data_dir, PathBuf::from("/f/notchling"));
        assert_eq!(source.root.fixture, Some(PathBuf::from("/f")));

        let real = real_stand_in().unwrap().notch_source();
        assert_eq!(real.root.claude_dir, PathBuf::from("/Users/me/.claude"));
        assert_eq!(
            real.root.data_dir,
            PathBuf::from("/Users/me/Library/Application Support/Notchling")
        );
        assert_eq!(real.root.fixture, None);
    }

    #[test]
    fn a_fixture_notch_keeps_finished_rows_however_old() {
        let root = DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat"));
        let far = 1_900_000_000_000;
        let loaded = root.notch_source().load(far);
        assert!(
            loaded.agents.iter().any(|a| a.name == "shell mode"),
            "{:?}",
            loaded.agents.iter().map(|a| &a.name).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_render_never_names_the_real_home() {
        let explicit = DataRoot::for_render(Some(Path::new("/f")));
        assert_eq!(explicit.claude_dir, PathBuf::from("/f/claude"));
        let default = DataRoot::for_render(None);
        assert!(default.fixture.is_some());
        assert!(!default.claude_dir.ends_with(".claude"));
        assert!(default.claude_dir.ends_with("claude"));
    }

    #[test]
    fn real_root_maps_keep_finished_sessions_and_updates_on_poll() {
        use crate::testutil::Scratch;
        use notchling_engine::settings::{Settings, DAY_MS, KEEP_FINISHED_KEY};
        use serde_json::json;

        let s = Scratch::new("chat-keep-finished");
        s.write(
            "claude/jobs/aa11bb22/state.json",
            r#"{"state":"done","sessionId":"three-days","cwd":"/w/p","updatedAt":"2026-10-31T10:00:00.000Z"}"#,
        );
        let root = DataRoot {
            claude_dir: s.path().join("claude"),
            data_dir: s.path().join("notchling"),
            codex_dir: s.path().join("codex"),
            antigravity_dir: s.path().join("antigravity-cli"),
            home: s.path().to_path_buf(),
            fixture: None,
        };
        assert_eq!(root.new_monitor().completed_window_ms, DAY_MS);

        let mut settings = Settings::open(&root.data_dir.join("settings.json")).unwrap();
        settings.set(KEEP_FINISHED_KEY, json!("7d")).unwrap();
        assert_eq!(root.new_monitor().completed_window_ms, 7 * DAY_MS);
        settings.set(KEEP_FINISHED_KEY, json!("30d")).unwrap();
        assert_eq!(root.new_monitor().completed_window_ms, 30 * DAY_MS);
        settings
            .set_unchecked(KEEP_FINISHED_KEY, json!("90d"))
            .unwrap();
        assert_eq!(root.new_monitor().completed_window_ms, DAY_MS);

        settings.set(KEEP_FINISHED_KEY, json!("1d")).unwrap();
        assert_eq!(
            DataRoot::fixture(s.path())
                .new_monitor()
                .completed_window_ms,
            i64::MAX / 4
        );

        settings.set(KEEP_FINISHED_KEY, json!("7d")).unwrap();
        let now = 1_793_700_000_000;
        let mut monitor = root.new_monitor();
        let mut locator = root.new_locator();
        let kept = root.sessions_with(&mut monitor, &mut locator, now);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].agent.id, "three-days");

        settings.set(KEEP_FINISHED_KEY, json!("1d")).unwrap();
        let pruned = root.sessions_with(&mut monitor, &mut locator, now);
        assert_eq!(monitor.completed_window_ms, DAY_MS);
        assert!(pruned.is_empty());
    }
}
