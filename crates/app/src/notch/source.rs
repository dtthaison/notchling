use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use notchling_engine::sessions::{Agent, Monitor, Probes, Roots};
use notchling_engine::settings::dirs::{data_dir, DirEnv};
use notchling_engine::settings::KeepFinished;
use notchling_engine::transcript::agent as transcript_agent;
use notchling_engine::transcript::codex;
use notchling_engine::transcript::model::Conversation;
use notchling_engine::transcript::snapshot::{self, Snapshot};

use super::requests::{self, HookRequest};
use crate::chat::{codex_list, notchling_list};
use crate::session_source::Others;
use crate::tools::foreign::{self, AgyList};
use crate::tools::live::ToolLive;
use crate::tools::requests::RowTool;
use crate::transcripts::Locator;

pub const DATA_ROOT_ENV: &str = "NOTCHLING_DATA_ROOT";

pub const ANTIGRAVITY_DIR: &str = ".gemini/antigravity-cli";

pub const APP_DIR: &str = "app";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataRoot {
    pub claude_dir: PathBuf,
    pub data_dir: PathBuf,
    pub codex_dir: PathBuf,
    pub antigravity_dir: PathBuf,
    pub fixture: Option<PathBuf>,
}

impl DataRoot {
    pub fn real() -> Option<DataRoot> {
        let env = DirEnv::from_process();
        let home = env.home.as_ref()?;
        Some(DataRoot {
            claude_dir: home.join(".claude"),
            data_dir: data_dir(&env)?,
            codex_dir: home.join(".codex"),
            antigravity_dir: home.join(ANTIGRAVITY_DIR),
            fixture: None,
        })
    }

    pub fn fixture(root: &Path) -> DataRoot {
        DataRoot {
            claude_dir: root.join("claude"),
            data_dir: root.join("notchling"),
            codex_dir: root.join("codex"),
            antigravity_dir: root.join("antigravity-cli"),
            fixture: Some(root.to_path_buf()),
        }
    }

    pub fn antigravity_copy_dir(&self) -> PathBuf {
        self.data_dir.join(APP_DIR).join("antigravity")
    }

    pub fn for_render() -> DataRoot {
        let root = std::env::var_os(DATA_ROOT_ENV)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/notch"));
        DataRoot::fixture(&root)
    }

    fn codex_lanes(&self) -> codex_list::Lanes<'_> {
        codex_list::Lanes {
            data_dir: &self.data_dir,
            codex_dir: &self.codex_dir,
        }
    }

    pub fn roots(&self) -> Roots {
        Roots {
            main_dir: self.claude_dir.clone(),
            lanes_file: self.data_dir.join("lanes.json"),
        }
    }

    pub fn projects_dir(&self) -> PathBuf {
        self.claude_dir.join("projects")
    }

    pub fn requests_dir(&self) -> PathBuf {
        self.data_dir.join("requests")
    }

    pub fn completed_window_ms(&self) -> i64 {
        if self.fixture.is_some() {
            i64::MAX / 4
        } else {
            KeepFinished::window_ms_in(&self.data_dir)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Loaded {
    pub agents: Vec<Agent>,
    pub snapshots: HashMap<String, Arc<Snapshot>>,
    pub requests: HashMap<String, HookRequest>,
}

pub type AgyReader = Arc<dyn Fn(&str) -> Option<Conversation> + Send + Sync>;

pub struct Source {
    pub root: DataRoot,
    monitor: Monitor,
    keep_everything: bool,
    locator: Locator,
    agy_list: AgyList,
    pub agy_reader: Option<AgyReader>,
    pub others: Option<Others>,
    pub opened: Option<String>,
}

impl Source {
    pub fn new(root: DataRoot) -> Source {
        let mut monitor = Monitor::default();
        monitor.completed_window_ms = root.completed_window_ms();
        let keep_everything = root.fixture.is_some();
        Source {
            locator: Locator::new(root.fixture.clone()),
            agy_list: AgyList::shared(root.antigravity_dir.clone(), root.antigravity_copy_dir())
                .keeping_removals_in(root.data_dir.clone()),
            root,
            monitor,
            keep_everything,
            agy_reader: None,
            others: None,
            opened: None,
        }
    }

    #[cfg(test)]
    pub fn agy_list(&self) -> &AgyList {
        &self.agy_list
    }

    pub fn completed_window_ms(&self) -> i64 {
        self.monitor.completed_window_ms
    }

    pub fn keeping_everything(root: DataRoot) -> Source {
        let mut source = Source::new(root);
        source.monitor.completed_window_ms = i64::MAX / 4;
        source.keep_everything = true;
        source
    }

    pub fn load(&mut self, now_ms: i64) -> Loaded {
        self.load_from(None, None, now_ms)
    }

    pub fn load_from(
        &mut self,
        claude: Option<Vec<Agent>>,
        prompts: Option<Vec<serde_json::Value>>,
        now_ms: i64,
    ) -> Loaded {
        self.load_live(claude, prompts, &ToolLive::default(), now_ms)
    }

    pub fn load_live(
        &mut self,
        claude: Option<Vec<Agent>>,
        prompts: Option<Vec<serde_json::Value>>,
        live: &ToolLive,
        now_ms: i64,
    ) -> Loaded {
        let mut agents = match claude {
            Some(agents) => agents,
            None => {
                if !self.keep_everything {
                    if let Some(keep) = KeepFinished::read(&self.root.data_dir) {
                        self.monitor.completed_window_ms = keep.window_ms();
                    }
                }
                self.monitor
                    .poll(&self.root.roots(), &Probes::from_proc(), now_ms)
            }
        };
        agents.retain(|agent| RowTool::of(&agent.id).is_some());
        let projects = self.root.projects_dir();
        let mut snapshots = HashMap::new();
        for agent in &agents {
            if agent.command.is_some() {
                continue;
            }
            if let Some(path) = self.locator.find(agent, &projects, now_ms) {
                let path = path.to_string_lossy();
                let read = if self.opened.as_deref() == Some(agent.id.as_str()) {
                    Arc::new(snapshot::read(&path))
                } else {
                    snapshot::row(&path)
                };
                snapshots.insert(agent.id.clone(), read);
            }
        }
        self.locator.retain(&agents);
        let shared = self.root.codex_lanes().shared();
        for mut agent in self.foreign_rows(live, now_ms) {
            let file = agent.transcript_path.take().map(PathBuf::from);
            let file = live.transcript_now(&agent.id, file, &shared);
            let file = file.map(|file| self.root.codex_lanes().file_now(file));
            agent.transcript_path = file.map(|file| file.to_string_lossy().into_owned());
            let conversation = match RowTool::of(&agent.id) {
                Some(RowTool::Codex) => agent.transcript_path.as_deref().map(codex::latest),
                Some(RowTool::Agy) if live.is_open(&agent.id) => self
                    .agy_reader
                    .as_ref()
                    .and_then(|read| read(&agent.id))
                    .map(Arc::new),
                _ => None,
            };
            if let Some(conversation) = conversation {
                snapshots.insert(agent.id.clone(), Arc::new(foreign::snapshot(&conversation)));
            }
            agents.push(agent);
        }
        for agent in self.notchling_rows(now_ms) {
            if agents.iter().any(|a| a.id == agent.id) {
                continue;
            }
            if let Some(path) = agent.transcript_path.as_deref() {
                let conversation = transcript_agent::latest(path);
                snapshots.insert(agent.id.clone(), Arc::new(foreign::snapshot(&conversation)));
            }
            agents.push(agent);
        }
        let requests = match prompts {
            Some(prompts) => requests::from_daemon(&prompts, &agents),
            None => requests::read_dir(&self.root.requests_dir(), now_ms as f64 / 1000.0),
        };
        Loaded {
            agents,
            snapshots,
            requests,
        }
    }

    fn notchling_rows(&self, now_ms: i64) -> Vec<Agent> {
        match &self.others {
            Some(others) => others
                .rows
                .iter()
                .filter(|row| notchling_list::is_row(&row.id))
                .cloned()
                .collect(),
            None => notchling_list::rows(&self.root.data_dir, self.root.fixture.is_some(), now_ms),
        }
    }

    fn foreign_rows(&mut self, live: &ToolLive, now_ms: i64) -> Vec<Agent> {
        let mut rows = match &self.others {
            Some(others) => others
                .rows
                .iter()
                .filter(|row| RowTool::of(&row.id).is_some() && !notchling_list::is_row(&row.id))
                .cloned()
                .collect(),
            None => self.read_foreign_rows(now_ms),
        };
        live.overlay(&mut rows);
        foreign::visible(rows, now_ms)
    }

    fn read_foreign_rows(&mut self, now_ms: i64) -> Vec<Agent> {
        let days = self.root.fixture.is_none().then_some(14);
        let sessions = self.root.codex_dir.join("sessions");
        let delegated = crate::chat::delegated::hidden_in(&self.root.data_dir);
        let rollouts = codex_list::rollouts_skipping(&sessions, days, now_ms, 30, &delegated);
        let listed = rollouts.shown.iter();
        let listed = listed.filter_map(|path| codex_list::session(path));
        let mut rows = self.root.codex_lanes().with_away(listed.collect());
        rows.extend(self.agy_list.rows(now_ms));
        rows.retain(|row| !delegated.contains(&row.id));
        rows
    }
}

pub fn whole(root: &DataRoot, agent: &Agent, now_ms: i64) -> Option<Arc<Snapshot>> {
    let mut locator = Locator::new(root.fixture.clone());
    let path = locator.find(agent, &root.projects_dir(), now_ms)?;
    Some(Arc::new(snapshot::read(&path.to_string_lossy())))
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn fixture_clock(agents: &[Agent]) -> i64 {
    agents.iter().map(|a| a.since_ms).max().unwrap_or(0) + 60_000
}

#[cfg(test)]
#[path = "light_tests.rs"]
mod light_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_engine::sessions::AgentGroup;

    fn fixture() -> DataRoot {
        DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/notch"))
    }

    fn loaded() -> Loaded {
        let mut source = Source::keeping_everything(fixture());
        let first = source.load(0);
        let now = fixture_clock(&first.agents);
        source.load(now)
    }

    #[test]
    fn the_fixture_has_a_row_in_every_tab() {
        let l = loaded();
        for group in [
            AgentGroup::NeedsInput,
            AgentGroup::Working,
            AgentGroup::Completed,
        ] {
            assert!(l.agents.iter().any(|a| a.group == group), "{group:?}");
        }
    }

    #[test]
    fn snapshots_are_found_by_session_id_without_a_link_path() {
        let l = loaded();
        let working = l
            .agents
            .iter()
            .find(|a| a.group == AgentGroup::Working)
            .unwrap();
        let snap = &l.snapshots[&working.id];
        assert!(!snap.lines.is_empty());
        assert!(snap.last_prompt.is_some());
    }

    #[test]
    fn the_fixture_holds_a_question_and_a_permission() {
        let l = loaded();
        assert!(l.snapshots.values().any(|s| s.question.is_some()));
        assert!(l
            .requests
            .values()
            .any(|r| r.kind == super::super::requests::RequestKind::Permission));
    }

    #[test]
    fn a_row_of_a_tool_this_version_does_not_know_is_not_in_the_notch() {
        let mut source = Source::keeping_everything(fixture());
        let now = fixture_clock(&source.load(0).agents);
        let claude = source.load(now).agents[0].clone();
        let sent = [&claude.id, "gemini:abc", "00000000000000a1/gemini:abc"].map(|id| Agent {
            id: id.to_owned(),
            ..claude.clone()
        });
        let loaded = source.load_from(Some(sent.to_vec()), None, now);
        assert!(loaded.agents.iter().any(|a| a.id == claude.id));
        assert!(loaded.agents.iter().all(|a| !a.id.contains("gemini")));
    }

    #[test]
    fn render_roots_never_name_the_real_home() {
        let root = DataRoot::for_render();
        assert!(!root.claude_dir.ends_with(".claude"));
        assert!(!root.codex_dir.ends_with(".codex"));
        assert!(!root.antigravity_dir.ends_with(".gemini/antigravity-cli"));
        assert_eq!(root.roots().main_dir, root.claude_dir);
        assert_eq!(root.requests_dir(), root.data_dir.join("requests"));
        assert_eq!(
            root.antigravity_copy_dir(),
            root.data_dir.join("app").join("antigravity")
        );
    }

    #[test]
    fn the_other_tools_rows_follow_the_notch_fixture_and_the_live_state() {
        use crate::tools::live::ToolLive;
        use notchling_engine::sessions::AgentTarget;
        let mut plain = Source::keeping_everything(fixture());
        let now = fixture_clock(&plain.load(0).agents);
        assert!(plain
            .load(now)
            .agents
            .iter()
            .all(|a| !a.id.starts_with("codex:") && !a.id.starts_with("agy:")));
        let mut live = ToolLive::default();
        let row = Agent {
            id: "agy:live-1".into(),
            name: "Edit hello".into(),
            project: "p".into(),
            cwd: "/w/p".into(),
            group: AgentGroup::Working,
            label: "Working".into(),
            detail: None,
            since_ms: now,
            target: AgentTarget::Resume {
                session_id: "live-1".into(),
                cwd: "/w/p".into(),
            },
            suggested_reply: None,
            transcript_path: None,
            host: "Antigravity".into(),
            headless: false,
            config_dir: None,
            command: None,
            resume_session_id: None,
            at_prompt: false,
            node: None,
            worktree_path: None,
            blocker: None,
        };
        live.apply(&notchling_local_api::Event {
            event: "session.changed".into(),
            data: serde_json::json!({"id": "agy:live-1", "row": row, "change": "turn_started"}),
        });
        plain.agy_reader = Some(Arc::new(|id: &str| {
            use notchling_engine::transcript::model::{ChatItem, ItemKind};
            (id == "agy:live-1").then(|| Conversation {
                items: vec![ChatItem {
                    id: "u".into(),
                    kind: ItemKind::user("Change hello.txt"),
                    date: None,
                }],
                ..Conversation::default()
            })
        }));
        let loaded = plain.load_live(None, None, &live, now);
        let agy = loaded
            .agents
            .iter()
            .find(|a| a.id == "agy:live-1")
            .expect("the daemon's row");
        assert_eq!(agy.group, AgentGroup::Working);
        assert_eq!(
            loaded.snapshots["agy:live-1"].last_prompt.as_deref(),
            Some("Change hello.txt")
        );
    }

    #[test]
    fn a_row_without_a_transcript_is_not_searched_again_at_once() {
        let mut source = Source::new(fixture());
        let mut ghost = notchling_engine::sessions::Agent {
            id: "no-such-session".into(),
            ..loaded().agents[0].clone()
        };
        ghost.transcript_path = None;
        let projects = source.root.projects_dir();
        assert_eq!(source.locator.find(&ghost, &projects, 1_000), None);
        assert!(source.locator.has_missed("no-such-session"));
        assert_eq!(source.locator.find(&ghost, &projects, 2_000), None);
        assert_eq!(fixture_clock(&[]), 60_000);
    }

    #[test]
    fn a_job_another_session_handed_to_codex_is_not_a_notch_row() {
        use notchling_engine::delegate::options::{Options, Tool};
        use notchling_engine::delegate::record::{self, Delegation};
        let s = crate::testutil::Scratch::new("notch-delegated");
        let rollout = |id: &str| {
            s.write(
                &format!("codex/sessions/2026/11/12/rollout-2026-11-12T09-00-00-{id}.jsonl"),
                &format!(
                    "{{\"timestamp\":\"2026-11-12T10:00:00.000Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"/w\"}}}}\n"
                ),
            )
        };
        rollout("mine");
        rollout("job");
        let options = Options {
            tool: Tool::Codex,
            prompt: "x".into(),
            model: None,
            effort: None,
            folder: "/w".into(),
            out: None,
            write: false,
            commands: Vec::new(),
            map: false,
            session: None,
            timeout: std::time::Duration::from_secs(1),
        };
        let mut job = Delegation::new("parent", "/w", &options, 1.0, 1);
        job.session = Some("job".into());
        record::write(&s.path().join("notchling").join(record::FOLDER), &job).unwrap();
        let mut source = Source::keeping_everything(DataRoot::fixture(s.path()));
        let rows = source.foreign_rows(&ToolLive::default(), 1_794_160_000_000);
        let ids: Vec<&str> = rows.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["codex:mine"]);
    }

    #[test]
    fn a_notchling_agent_session_is_a_notch_row_with_a_snapshot_once() {
        let s = crate::testutil::Scratch::new("notch-notchling-agent");
        s.write(
            "notchling/agent/sessions/2026/12/05/dd88bb22.jsonl",
            concat!(
                r#"{"t":"meta","id":"dd88bb22","cwd":"/tmp/work","endpoint":"proxy","model":"m-1","mode":"plan","ts":1}"#,
                "\n",
                r#"{"t":"user","text":"hello there"}"#,
                "\n"
            ),
        );
        let mut source = Source::keeping_everything(DataRoot::fixture(s.path()));
        let loaded = source.load_live(
            Some(Vec::new()),
            Some(Vec::new()),
            &ToolLive::default(),
            1_796_000_000_000,
        );
        let ids: Vec<&str> = loaded.agents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["notchling:dd88bb22"]);
        assert!(loaded.snapshots.contains_key("notchling:dd88bb22"));
    }

    #[test]
    fn source_maps_keep_finished_sessions_and_updates_on_load() {
        use crate::testutil::Scratch;
        use notchling_engine::settings::{Settings, DAY_MS, KEEP_FINISHED_KEY};
        use serde_json::json;

        let s = Scratch::new("notch-keep-finished");
        s.write(
            "claude/jobs/aa11bb22/state.json",
            r#"{"state":"done","sessionId":"three-days","cwd":"/w/p","updatedAt":"2026-10-31T10:00:00.000Z"}"#,
        );
        let root = DataRoot {
            claude_dir: s.path().join("claude"),
            data_dir: s.path().join("notchling"),
            codex_dir: s.path().join("codex"),
            antigravity_dir: s.path().join("antigravity-cli"),
            fixture: None,
        };
        assert_eq!(Source::new(root.clone()).completed_window_ms(), DAY_MS);

        let mut settings = Settings::open(&root.data_dir.join("settings.json")).unwrap();
        settings.set(KEEP_FINISHED_KEY, json!("7d")).unwrap();
        assert_eq!(Source::new(root.clone()).completed_window_ms(), 7 * DAY_MS);
        settings.set(KEEP_FINISHED_KEY, json!("30d")).unwrap();
        assert_eq!(Source::new(root.clone()).completed_window_ms(), 30 * DAY_MS);
        settings
            .set_unchecked(KEEP_FINISHED_KEY, json!("90d"))
            .unwrap();
        assert_eq!(Source::new(root.clone()).completed_window_ms(), DAY_MS);

        settings.set(KEEP_FINISHED_KEY, json!("1d")).unwrap();
        let now = 1_793_700_000_000;
        let mut fixture_src = Source::new(DataRoot::fixture(s.path()));
        assert_eq!(fixture_src.completed_window_ms(), i64::MAX / 4);
        assert_eq!(fixture_src.load(now).agents.len(), 1);
        assert_eq!(fixture_src.completed_window_ms(), i64::MAX / 4);

        settings.set(KEEP_FINISHED_KEY, json!("7d")).unwrap();
        let mut source = Source::new(root);
        let kept = source.load(now);
        assert_eq!(kept.agents.len(), 1);
        assert_eq!(kept.agents[0].id, "three-days");

        settings.set(KEEP_FINISHED_KEY, json!("1d")).unwrap();
        let pruned = source.load(now);
        assert_eq!(source.completed_window_ms(), DAY_MS);
        assert!(pruned.agents.is_empty());
    }

    const NOW: i64 = 1_794_160_000_000;

    fn held(tag: &str) -> crate::testutil::Scratch {
        let s = crate::testutil::Scratch::new(tag);
        for id in ["listed", "unlisted"] {
            s.write(
                &format!("codex/sessions/2026/11/12/rollout-2026-11-12T09-00-00-{id}.jsonl"),
                &format!(
                    "{{\"timestamp\":\"2026-11-12T10:00:00.000Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"/w\"}}}}\n"
                ),
            );
        }
        for (file, id) in [
            (
                "notchling/agent/sessions/2026/12/05/dd88bb22.jsonl",
                "dd88bb22",
            ),
            ("elsewhere/ee99cc33.jsonl", "ee99cc33"),
        ] {
            s.write(
                file,
                &format!(
                    "{{\"t\":\"meta\",\"id\":\"{id}\",\"cwd\":\"/tmp/work\",\"endpoint\":\"proxy\",\"model\":\"m-1\",\"mode\":\"plan\",\"ts\":1}}\n{{\"t\":\"user\",\"text\":\"hello\"}}\n"
                ),
            );
        }
        s
    }

    fn given(id: &str, path: Option<PathBuf>) -> Agent {
        Agent {
            id: id.to_owned(),
            since_ms: NOW - 1_000,
            group: AgentGroup::Completed,
            command: None,
            transcript_path: path.map(|p| p.to_string_lossy().into_owned()),
            ..loaded().agents[0].clone()
        }
    }

    fn ids(loaded: &Loaded) -> Vec<&str> {
        let mut ids: Vec<&str> = loaded.agents.iter().map(|a| a.id.as_str()).collect();
        ids.sort_unstable();
        ids
    }

    fn polled(source: &mut Source) -> Loaded {
        source.load_live(
            Some(Vec::new()),
            Some(Vec::new()),
            &ToolLive::default(),
            NOW,
        )
    }

    #[test]
    fn the_notch_shows_the_daemons_rows_and_reads_no_other_tool_folder() {
        let s = held("notch-others");
        let mut source = Source::keeping_everything(DataRoot::fixture(s.path()));
        let rollout = s
            .path()
            .join("codex/sessions/2026/11/12/rollout-2026-11-12T09-00-00-listed.jsonl");
        source.others = Some(Others::new(
            vec![
                given("codex:listed", Some(rollout)),
                given("agy:daemon", None),
                given(
                    "notchling:ee99cc33",
                    Some(s.path().join("elsewhere/ee99cc33.jsonl")),
                ),
            ],
            vec![given("codex:job", None)],
        ));
        let loaded = polled(&mut source);
        assert_eq!(
            ids(&loaded),
            ["agy:daemon", "codex:listed", "notchling:ee99cc33"]
        );
        assert!(loaded.snapshots.contains_key("codex:listed"));
        assert!(loaded.snapshots.contains_key("notchling:ee99cc33"));
        assert!(!source.agy_list().was_listed());
    }

    #[test]
    fn a_codex_row_shows_its_latest_lines_and_the_whole_conversation_is_not_kept() {
        let s = held("notch-codex-tail");
        let file = "codex/sessions/2026/11/12/rollout-2026-11-12T09-00-00-long.jsonl";
        let line = |payload: serde_json::Value| {
            let at = "2026-11-12T10:00:00.000Z";
            serde_json::json!({"timestamp": at, "type": "response_item", "payload": payload})
        };
        let text: String = (0..200)
            .flat_map(|n| {
                let id = format!("c{n}");
                let said = |kind: &str| serde_json::json!([{"type": kind, "text": format!("Part {n}")}]);
                [
                    line(serde_json::json!({"type": "message", "role": "user", "content": said("input_text")})),
                    line(serde_json::json!({"type": "message", "role": "assistant", "content": said("output_text")})),
                    line(serde_json::json!({"type": "function_call", "name": "shell", "call_id": id})),
                    line(serde_json::json!({"type": "function_call_output", "call_id": id, "output": "ok"})),
                ]
            })
            .map(|line| format!("{line}\n"))
            .collect();
        s.write(file, &text);
        let path = s.path().join(file);
        let mut source = Source::keeping_everything(DataRoot::fixture(s.path()));
        source.others = Some(Others::new(
            vec![given("codex:long", Some(path.clone()))],
            Vec::new(),
        ));
        let shown = polled(&mut source).snapshots["codex:long"].clone();
        let path = path.to_string_lossy();
        assert!(!codex::is_current(&path), "the notch kept all of it");
        let whole = foreign::snapshot(&codex::read(&path));
        let said =
            |s: &Snapshot| -> Vec<_> { s.lines.iter().map(|l| (l.kind, l.text.clone())).collect() };
        assert_eq!(said(&shown), said(&whole));
        assert_eq!(shown.lines.len(), codex::LATEST_ITEMS);
        assert_eq!(shown.last_prompt.as_deref(), Some("Part 199"));
        assert_eq!(shown.last_prompt, whole.last_prompt);
    }

    #[test]
    fn a_notchling_agent_row_shows_its_latest_lines_and_the_whole_conversation_is_not_kept() {
        let s = held("notch-agent-rows");
        let file = "agent-rows/long.jsonl";
        s.write(file, &super::light_tests::long_agent_transcript(200));
        let path = s.path().join(file);
        let mut source = Source::keeping_everything(DataRoot::fixture(s.path()));
        source.others = Some(Others::new(
            vec![given("notchling:long", Some(path.clone()))],
            Vec::new(),
        ));
        let shown = polled(&mut source).snapshots["notchling:long"].clone();
        let path = path.to_string_lossy();
        assert!(
            !transcript_agent::is_current(&path),
            "the notch kept all of it"
        );
        let whole = foreign::snapshot(&transcript_agent::read(&path));
        super::light_tests::same_text(&shown, &whole);
    }

    #[test]
    fn without_the_daemons_list_the_notch_reads_folders_and_an_empty_list_shows_none() {
        let s = held("notch-no-others");
        let mut source = Source::keeping_everything(DataRoot::fixture(s.path()));
        assert_eq!(
            ids(&polled(&mut source)),
            ["codex:listed", "codex:unlisted", "notchling:dd88bb22"]
        );
        assert!(source.agy_list().was_listed());
        source.others = Some(Others::default());
        assert!(polled(&mut source).agents.is_empty());
    }
}
