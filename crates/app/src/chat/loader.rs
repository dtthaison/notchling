use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use notchling_engine::contract::{Registry, Tool as SubTool};
use notchling_engine::sessions::job_fan::{state_path, FanEntry, FanKind, FanReader};
use notchling_engine::sessions::{Agent, AgentTarget, Monitor};
use notchling_engine::tools::agy::elsewhere;
use notchling_engine::tools::codex::children::{ChildSource, DayFolders};
use notchling_engine::transcript::agent;
use notchling_engine::transcript::codex;
use notchling_engine::transcript::model::{BackgroundShell, Conversation};
use notchling_engine::transcript::open::Hold;
use notchling_engine::transcript::shell_titles::ShellTitles;
use notchling_engine::transcript::snapshot::PendingQuestion;
use notchling_engine::transcript::subagents::{self, Origin, Subagent};
use notchling_local_api::SOCKET_NAME;

use super::codex_children::{DaemonChildren, Kept};
use super::data::{DataRoot, Session, Tool};
use super::inspector::SubagentRow;
use super::job_fan::{earliest_start, extra_shells_described, mark_running, FanOutputs};
use super::log::{self, Change};
use super::paging::{Counts, Tree};
use super::subagent_rows::{decorate, Disk, SubagentRows};
use crate::notch::requests::{self, HookRequest};
use crate::session_source::Others;
use crate::tools::foreign::AgyList;
use crate::tools::live::{mark_working, ToolLive};
use crate::tools::requests::is_draft;
use crate::transcripts::Locator;

#[derive(Clone, Debug)]
pub struct Loaded {
    pub sessions: Vec<Session>,
    pub selected: Option<String>,
    pub conversation: Arc<Conversation>,
    pub change: Option<(Arc<Conversation>, Change)>,
    pub subagents: Vec<Subagent>,
    pub subagent_rows: Vec<SubagentRow>,
    pub subagent_counts: Counts,
    pub fan_shells: Vec<BackgroundShell>,
    pub delegated: HashSet<String>,
    pub held: BTreeSet<String>,
    pub pruned: HashSet<String>,
    pub job_parents: HashSet<String>,
    pub folders_gone: HashSet<String>,
    pub subagent: Option<(String, Arc<Conversation>)>,
    pub question: Option<PendingQuestion>,
    pub requests: HashMap<String, HookRequest>,
    pub now_ms: i64,
    pub partial: bool,
}

pub struct Loader {
    root: DataRoot,
    monitor: Monitor,
    locator: Locator,
    agy: AgyList,
    pub files_prompts: bool,
    pub others: Option<Others>,
    quick_switch: bool,
    pub subagent_path: Option<String>,
    pub subagent_origin: Origin,
    pub more_subagents: usize,
    pub open_groups: HashSet<String>,
    pub more_under: HashMap<String, usize>,
    pub past: Vec<Session>,
    pub open: Option<Session>,
    pub machines: super::delegated::Machines,
    tree: Tree,
    registry: Arc<Registry>,
    children: Arc<dyn ChildSource>,
    peeked: SubagentRows,
    fans: FanReader,
    fan_outputs: FanOutputs,
    shell_titles: ShellTitles,
    agy_log: Option<AgyLog>,
    last: Option<(String, Arc<Conversation>)>,
    files: HashMap<String, PathBuf>,
    on_screen: Hold,
}

fn goes_on(files: &mut HashMap<String, PathBuf>, session: &Session) {
    let Some(file) = &session.transcript else {
        return;
    };
    match files.insert(session.agent.id.clone(), file.clone()) {
        Some(before) if before != *file => {
            codex::goes_on_in(&before.to_string_lossy(), &file.to_string_lossy());
        }
        _ => {}
    }
}

impl Loader {
    pub fn new(root: DataRoot) -> Loader {
        let source: Arc<dyn ChildSource> = if root.fixture.is_some() {
            Arc::new(DayFolders)
        } else {
            Arc::new(DaemonChildren::new(Box::new(Kept::socket(
                root.data_dir.join(SOCKET_NAME),
                env!("CARGO_PKG_VERSION").to_string(),
            ))))
        };
        Loader::with_children(root, source)
    }

    pub fn with_children(root: DataRoot, source: Arc<dyn ChildSource>) -> Loader {
        let registry = Arc::new(Registry::with_sources(source.clone()));
        Loader {
            registry: registry.clone(),
            children: source,
            quick_switch: false,
            monitor: root.new_monitor(),
            locator: root.new_locator(),
            agy: root.new_agy_list(),
            files_prompts: false,
            others: None,
            subagent_path: None,
            subagent_origin: Origin::default(),
            more_subagents: 0,
            open_groups: HashSet::new(),
            more_under: HashMap::new(),
            past: Vec::new(),
            open: None,
            machines: super::delegated::Machines::default(),
            tree: Tree::default(),
            peeked: SubagentRows::new(Disk(registry.clone())),
            fans: FanReader::default(),
            fan_outputs: FanOutputs::default(),
            shell_titles: ShellTitles::default(),
            agy_log: None,
            last: None,
            on_screen: Hold::default(),
            files: HashMap::new(),
            root,
        }
    }

    pub fn quick_on_switch(mut self) -> Loader {
        self.quick_switch = true;
        self
    }

    #[cfg(test)]
    pub fn agy_list(&self) -> &AgyList {
        &self.agy
    }

    pub fn load(&mut self, selected: Option<&str>, now_ms: i64) -> Loaded {
        self.load_from(selected, None, now_ms)
    }

    pub fn load_from(
        &mut self,
        selected: Option<&str>,
        claude: Option<Vec<Agent>>,
        now_ms: i64,
    ) -> Loaded {
        self.load_live(selected, claude, &ToolLive::default(), now_ms)
    }

    pub fn load_live(
        &mut self,
        selected: Option<&str>,
        claude: Option<Vec<Agent>>,
        live: &ToolLive,
        now_ms: i64,
    ) -> Loaded {
        let listed = self.root.sessions_from(
            &mut self.monitor,
            &mut self.locator,
            &mut self.agy,
            claude,
            self.others.as_ref(),
            now_ms,
        );
        let mut agents: Vec<Agent> = listed.iter().map(|s| s.agent.clone()).collect();
        live.overlay(&mut agents);
        let held = notchling_engine::tools::held_turns::read(&self.root.data_dir);
        let held_rows = agents.iter_mut().filter(|a| held.contains(&a.id));
        held_rows.for_each(mark_working);
        super::rename::overlay(&self.root.data_dir, &mut agents);
        let shared = self.root.codex_lanes().shared();
        let mut sessions: Vec<Session> = agents
            .into_iter()
            .filter_map(|agent| {
                let file = match listed.iter().find(|s| s.agent.id == agent.id) {
                    Some(known) => {
                        live.transcript_now(&agent.id, known.transcript.clone(), &shared)
                    }
                    None => agent
                        .transcript_path
                        .as_ref()
                        .filter(|_| agent.node.is_none())
                        .map(PathBuf::from),
                };
                Some(Session {
                    transcript: file.map(|file| self.root.codex_lanes().file_now(file)),
                    tool: Tool::of(&agent.id)?,
                    agent,
                })
            })
            .collect();
        let hidden = super::sidebar_completed::all_ids(&sessions);
        let past = super::sidebar_completed::without_hidden(self.past.clone(), &hidden);
        let extra: Vec<Session> = past
            .into_iter()
            .filter(|p| !sessions.iter().any(|s| s.agent.id == p.agent.id))
            .collect();
        sessions.extend(extra);
        if let Some(open) = self.open.take() {
            let listed = sessions.iter().any(|s| s.agent.id == open.agent.id);
            if !listed && super::closed::continued_as(&open, &sessions).is_none() {
                sessions.push(open);
            }
        }
        let selected = selected
            .filter(|id| is_draft(id) || sessions.iter().any(|s| s.agent.id == *id))
            .map(str::to_owned)
            .or_else(|| sessions.first().map(|s| s.agent.id.clone()));
        let session = selected
            .as_deref()
            .and_then(|id| sessions.iter().find(|s| s.agent.id == id));
        let requests = if self.files_prompts {
            requests::read_dir(&self.root.data_dir.join("requests"), now_ms as f64 / 1000.0)
        } else {
            HashMap::new()
        };
        let delegations = self.root.delegations();
        let delegated = super::delegated::hidden(&delegations);
        let folder = super::delegated::folder(&self.root.data_dir);
        let pruned = notchling_engine::delegate::record::dropped_rows(&folder)
            .into_iter()
            .collect();
        let job_parents = {
            let now = now_ms as f64 / 1000.0;
            let alive = &notchling_engine::delegate::record::pid_alive;
            let roots = std::cell::OnceCell::new();
            super::sidebar_running::job_parents(&delegations, now, alive, &|r| {
                let roots = roots.get_or_init(|| self.root.subagent_roots());
                super::sidebar_running::last_changed(r, roots, now, alive)
            })
        };
        let folders_gone = if self.root.fixture.is_some() {
            HashSet::new()
        } else {
            super::folder_gone::gone_folders(&sessions)
        };
        let switched = self.last.as_ref().map(|(id, _)| id) != selected.as_ref();
        let partial = self.quick_switch && switched && session.is_some();
        self.hold_open(session);
        let conversation = session.map_or_else(Arc::default, |s| {
            let shown = self.last.as_ref().filter(|(id, _)| *id == s.agent.id);
            let file = s.transcript.as_deref();
            let moving = file.is_some_and(|file| self.root.codex_lanes().left(file));
            match shown.filter(|_| moving) {
                Some((_, shown)) => Arc::clone(shown),
                None => {
                    goes_on(&mut self.files, s);
                    self.root.conversation_shared(s)
                }
            }
        });
        let fan = match session {
            Some(session) if !partial => self.fan_of(session),
            _ => Arc::default(),
        };
        let tmp = self.root.task_tmp();
        if !partial {
            self.fan_outputs.keep_only(&fan);
        }
        let descriptions = match session {
            Some(session) if !partial => self.fan_descriptions(session, &fan, &conversation),
            _ => HashMap::new(),
        };
        let outputs = &mut self.fan_outputs;
        let fan_shells = extra_shells_described(&fan, &conversation, &descriptions, &mut |entry| {
            outputs.lookup(&tmp, entry, now_ms)
        });
        let (subagents, subagent_rows, subagent_counts) = if partial {
            (Vec::new(), Vec::new(), Counts::default())
        } else {
            self.subagents_of(session, &selected, &conversation, &fan, now_ms)
        };
        let question = session
            .filter(|s| s.tool == Tool::Claude && s.agent.command.is_none())
            .and_then(|_| conversation.pending_question.clone());
        let change = match (&selected, self.last.take()) {
            (Some(id), Some((last_id, last))) if *id == last_id => {
                let change = log::diff(&last, &conversation);
                Some((last, change))
            }
            _ => None,
        };
        self.last = selected
            .as_ref()
            .map(|id| (id.clone(), Arc::clone(&conversation)));
        let subagent = self
            .subagent_path
            .clone()
            .filter(|path| !path.is_empty())
            .map(|path| {
                let read = self.read_subagent(&path);
                (path, read)
            });
        Loaded {
            sessions,
            selected,
            conversation,
            change,
            subagents,
            subagent_rows,
            subagent_counts,
            fan_shells,
            delegated,
            held,
            pruned,
            job_parents,
            folders_gone,
            subagent,
            question,
            requests,
            now_ms,
            partial,
        }
    }

    fn hold_open(&self, session: Option<&Session>) {
        let shown = session.and_then(|s| s.transcript.as_deref());
        let shown = shown.map(|path| path.to_string_lossy().into_owned());
        let child = self.subagent_path.clone().filter(|path| !path.is_empty());
        self.on_screen.set(shown.into_iter().chain(child));
    }

    fn subagents_of(
        &mut self,
        session: Option<&Session>,
        selected: &Option<String>,
        conversation: &Conversation,
        fan: &[FanEntry],
        now_ms: i64,
    ) -> (Vec<Subagent>, Vec<SubagentRow>, Counts) {
        let mut subagents = session.map_or_else(Vec::new, |session| {
            let listed = self.root.subagents_in(
                &self.registry,
                session,
                conversation,
                now_ms as f64 / 1000.0,
            );
            self.children.done();
            listed
        });
        mark_running(&mut subagents, fan);
        let mut more = std::mem::take(&mut self.more_under);
        more.insert(String::new(), std::mem::take(&mut self.more_subagents));
        let shown = self
            .tree
            .show(selected.as_deref(), &subagents, &self.open_groups, &more);
        let indexes: Vec<usize> = shown.entries.iter().map(|e| e.index).collect();
        let names = super::delegated::machine_labels(&self.root.delegations(), &self.machines);
        let mut rows = self.peeked.rows_on(&subagents, &indexes, &names);
        decorate(&mut rows, &shown);
        (subagents, rows, shown.counts)
    }
}

impl Loader {
    fn fan_descriptions(
        &mut self,
        session: &Session,
        fan: &[FanEntry],
        conversation: &Conversation,
    ) -> HashMap<String, String> {
        let known: HashSet<&str> = conversation.shells.iter().map(|s| s.id.as_str()).collect();
        let wanted: Vec<&FanEntry> = fan
            .iter()
            .filter(|e| e.kind == FanKind::Shell && !known.contains(e.id.as_str()))
            .collect();
        let Some(transcript) = session.transcript.as_deref().filter(|_| !wanted.is_empty()) else {
            return HashMap::new();
        };
        let since = earliest_start(&wanted);
        let ids: Vec<String> = wanted.iter().map(|e| e.id.clone()).collect();
        let dir = subagents::folder(&transcript.to_string_lossy());
        self.shell_titles.read(Path::new(&dir), &ids, since)
    }

    fn fan_of(&mut self, session: &Session) -> Arc<Vec<FanEntry>> {
        let AgentTarget::Job(short) = &session.agent.target else {
            return Arc::default();
        };
        if session.tool != Tool::Claude
            || session.agent.node.is_some()
            || super::remote::is_remote(&session.agent)
        {
            return Arc::default();
        }
        let dir = session
            .agent
            .config_dir
            .as_deref()
            .map_or_else(|| self.root.claude_dir.clone(), PathBuf::from);
        state_path(&dir, short).map_or_else(Arc::default, |path| self.fans.read(&path))
    }
}

struct AgyLog {
    path: String,
    stamp: Option<(u64, std::time::SystemTime)>,
    conversation: Arc<Conversation>,
}

impl Loader {
    fn read_subagent(&mut self, path: &str) -> Arc<Conversation> {
        match self.subagent_origin.tool {
            SubTool::Claude => subagents::read_shared(path),
            SubTool::Notchling => agent::read_shared(path),
            SubTool::Codex => codex::read_shared(path),
            SubTool::Antigravity => {
                let stamp = std::fs::metadata(path)
                    .ok()
                    .and_then(|m| Some((m.len(), m.modified().ok()?)));
                if let Some(last) = &self.agy_log {
                    if last.path == path && last.stamp == stamp {
                        return last.conversation.clone();
                    }
                }
                let (conversation, _) = elsewhere::from_log_file(Path::new(path), None);
                let conversation = Arc::new(conversation);
                self.agy_log = Some(AgyLog {
                    path: path.to_string(),
                    stamp,
                    conversation: conversation.clone(),
                });
                conversation
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn terminal_world(s: &crate::testutil::Scratch) -> PathBuf {
        s.write(
            "claude/projects/-work-app/term-1.jsonl",
            "{\"type\":\"user\",\"timestamp\":\"2026-11-08T08:00:00.000Z\",\"message\":{\"role\":\"user\",\"content\":\"hello\"}}\n",
        );
        let pid = std::process::id();
        s.write(
            &format!("claude/sessions/{pid}.json"),
            &format!(
                r#"{{"sessionId":"term-1","pid":{pid},"cwd":"/work/app","status":"idle","name":"terminal one","startedAt":1794160000000}}"#
            ),
        )
    }

    #[test]
    fn a_loader_keeps_its_monitor_so_an_ended_terminal_session_shows_as_exited() {
        let s = crate::testutil::Scratch::new("loader-exited");
        let file = terminal_world(&s);
        let mut loader = Loader::new(DataRoot::fixture(s.path()));

        let first = loader.load(None, 1_000);
        let row = first.sessions.iter().find(|r| r.agent.id == "term-1");
        assert_eq!(row.map(|r| r.agent.label.as_str()), Some("Idle"));

        std::fs::remove_file(&file).unwrap();
        let second = loader.load(first.selected.as_deref(), 2_000);
        let row = second.sessions.iter().find(|r| r.agent.id == "term-1");
        assert_eq!(row.map(|r| r.agent.label.as_str()), Some("Exited"));
        assert!(!second.conversation.items.is_empty());
    }

    #[test]
    fn a_loader_selects_the_asked_session_else_the_first_listed() {
        let s = crate::testutil::Scratch::new("loader-select");
        terminal_world(&s);
        let mut loader = Loader::new(DataRoot::fixture(s.path()));
        assert_eq!(loader.load(None, 1_000).selected.as_deref(), Some("term-1"));
        assert_eq!(
            loader.load(Some("gone"), 1_000).selected.as_deref(),
            Some("term-1")
        );
        assert_eq!(
            loader.load(Some("term-1"), 1_000).selected.as_deref(),
            Some("term-1")
        );
        let empty = crate::testutil::Scratch::new("loader-empty");
        let none = Loader::new(DataRoot::fixture(empty.path())).load(Some("x"), 1_000);
        assert_eq!(none.selected, None);
        assert!(none.sessions.is_empty() && none.conversation.items.is_empty());
    }

    #[test]
    fn a_row_of_a_tool_this_version_does_not_know_is_not_in_the_sidebar() {
        let s = crate::testutil::Scratch::new("loader-unknown-tool");
        terminal_world(&s);
        let mut loader = Loader::new(DataRoot::fixture(s.path()));
        let claude = loader.load(None, 1_000).sessions[0].agent.clone();
        let sent = ["term-1", "gemini:abc", "00000000000000a1/gemini:abc"].map(|id| Agent {
            id: id.to_owned(),
            ..claude.clone()
        });
        let loaded = loader.load_from(Some("gemini:abc"), Some(sent.to_vec()), 2_000);
        let listed: Vec<&str> = loaded
            .sessions
            .iter()
            .map(|r| r.agent.id.as_str())
            .collect();
        assert_eq!(listed, ["term-1"]);
        assert_eq!(loaded.selected.as_deref(), Some("term-1"));
    }

    #[test]
    fn a_live_row_the_files_do_not_list_is_selectable_with_its_tool() {
        use notchling_engine::sessions::{AgentGroup, AgentTarget};
        let s = crate::testutil::Scratch::new("loader-live");
        let mut loader = Loader::new(DataRoot::fixture(s.path()));
        let row = Agent {
            id: "agy:new-1".into(),
            name: "Edit hello".into(),
            project: "p".into(),
            cwd: "/w/p".into(),
            group: AgentGroup::Working,
            label: "Working".into(),
            detail: None,
            since_ms: 1_000,
            target: AgentTarget::Resume {
                session_id: "new-1".into(),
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
        let mut live = ToolLive::default();
        live.apply(&notchling_local_api::Event {
            event: "session.changed".into(),
            data: serde_json::json!({"id": "agy:new-1", "row": row, "change": "turn_started"}),
        });
        let loaded = loader.load_live(Some("agy:new-1"), None, &live, 1_000);
        assert_eq!(loaded.selected.as_deref(), Some("agy:new-1"));
        let session = &loaded.sessions[0];
        assert_eq!(
            (session.tool, session.agent.group),
            (Tool::Antigravity, AgentGroup::Working)
        );
        assert!(
            loaded.conversation.items.is_empty(),
            "the daemon's, not the files'"
        );
    }

    #[test]
    fn an_open_subagent_is_read_with_each_load_and_none_when_nothing_is_open() {
        let s = crate::testutil::Scratch::new("loader-subagent");
        let session = terminal_world(&s);
        let line = "{\"type\":\"user\",\"isSidechain\":true,\"timestamp\":\"2026-11-08T08:00:00.000Z\",\"message\":{\"role\":\"user\",\"content\":\"look around\"}}\n";
        let file = s.write(
            "claude/projects/-work-app/term-1/subagents/agent-a1.jsonl",
            line,
        );
        assert!(session.exists());
        let mut loader = Loader::new(DataRoot::fixture(s.path()));

        assert!(loader.load(None, 1_000).subagent.is_none());

        let path = file.to_string_lossy().into_owned();
        loader.subagent_path = Some(path.clone());
        let loaded = loader.load(None, 2_000);
        let (read_path, conversation) = loaded.subagent.expect("the open subagent is read");
        assert_eq!(read_path, path);
        assert_eq!(conversation.items.len(), 1);
        assert_eq!(loaded.subagents.len(), 1);
    }

    fn handed_to_codex(s: &crate::testutil::Scratch) -> std::path::PathBuf {
        use notchling_engine::delegate::options::{Options, Tool as DelegateTool};
        use notchling_engine::delegate::record::{self, Delegation};
        let options = Options {
            tool: DelegateTool::Codex,
            prompt: "Review the diff".into(),
            model: Some("gpt-5.5".into()),
            effort: Some("high".into()),
            folder: "/work/app".into(),
            out: None,
            write: false,
            commands: Vec::new(),
            map: false,
            session: None,
            timeout: std::time::Duration::from_secs(30),
        };
        let mut job = Delegation::new(
            "term-1",
            "/work/app",
            &options,
            1_794_160_100.0,
            std::process::id(),
        );
        job.session = Some("c1".into());
        record::write(&s.path().join("notchling").join(record::FOLDER), &job)
            .expect("write record");
        s.write(
            "codex/sessions/2026/11/12/rollout-2026-11-12T09-00-00-c1.jsonl",
            concat!(
                r#"{"timestamp":"2026-11-12T10:00:00.000Z","type":"session_meta","payload":{"id":"c1","cwd":"/work/app"}}"#,
                "\n",
                r#"{"timestamp":"2026-11-12T10:00:01.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Review the diff"}]}}"#,
                "\n",
            ),
        )
    }

    #[cfg(unix)]
    #[test]
    fn a_job_handed_to_codex_is_a_subagent_of_its_session_and_not_a_sidebar_row() {
        let s = crate::testutil::Scratch::new("loader-delegated");
        terminal_world(&s);
        let rollout = handed_to_codex(&s);
        let mut loader = Loader::new(DataRoot::fixture(s.path()));
        let loaded = loader.load(Some("term-1"), 1_794_160_200_000);

        let jobs: Vec<_> = loaded
            .subagents
            .iter()
            .filter(|a| a.origin == Origin::delegated(SubTool::Codex))
            .collect();
        assert_eq!(jobs.len(), 1, "{:?}", loaded.subagents);
        assert_eq!(jobs[0].description, "Review the diff");
        assert_eq!(jobs[0].path, rollout.to_string_lossy());
        assert!(loaded.delegated.contains("codex:c1"));
        assert!(loaded.sessions.iter().any(|x| x.agent.id == "codex:c1"));

        let other = loaded
            .sessions
            .iter()
            .find(|x| x.agent.id == "codex:c1")
            .map(|x| x.agent.id.clone());
        let on_codex = loader.load(other.as_deref(), 1_794_160_200_000);
        assert!(on_codex.subagents.is_empty());
    }

    #[test]
    fn an_open_job_is_read_by_its_tools_reader() {
        let s = crate::testutil::Scratch::new("loader-delegated-open");
        terminal_world(&s);
        let rollout = handed_to_codex(&s);
        let mut loader = Loader::new(DataRoot::fixture(s.path()));
        loader.subagent_path = Some(rollout.to_string_lossy().into_owned());
        loader.subagent_origin = Origin::delegated(SubTool::Codex);
        let (_, conversation) = loader
            .load(Some("term-1"), 1_794_160_200_000)
            .subagent
            .expect("the open job is read");
        assert_eq!(conversation.items.len(), 1, "{:?}", conversation.items);

        let log = s.write(
            "agy/log.jsonl",
            "{\"type\":\"USER_INPUT\",\"step_index\":0,\"content\":{\"user_input\":\"<USER_REQUEST>hi</USER_REQUEST>\"}}\n",
        );
        loader.subagent_path = Some(log.to_string_lossy().into_owned());
        loader.subagent_origin = Origin::delegated(SubTool::Antigravity);
        let first = loader
            .load(Some("term-1"), 1_794_160_201_000)
            .subagent
            .expect("read");
        let second = loader
            .load(Some("term-1"), 1_794_160_202_000)
            .subagent
            .expect("read");
        assert!(
            Arc::ptr_eq(&first.1, &second.1),
            "an unchanged log is the same conversation"
        );
    }

    #[test]
    fn a_turn_the_daemon_holds_reads_working() {
        use notchling_engine::sessions::AgentGroup;
        let s = crate::testutil::Scratch::new("loader-held");
        terminal_world(&s);
        let mut loader = Loader::new(DataRoot::fixture(s.path()));
        let before = loader.load(None, 1_000);
        assert!(before.held.is_empty());
        let mut live = ToolLive::default();
        let mut row = before.sessions[0].agent.clone();
        row.id = "codex:held-1".into();
        row.group = AgentGroup::Completed;
        live.rows.insert(row.id.clone(), Some(row));
        let saved = serde_json::json!({"held": ["codex:held-1"]}).to_string();
        s.write("notchling/turns-running.json", &saved);
        let loaded = loader.load_live(None, None, &live, 2_000);
        assert!(loaded.held.contains("codex:held-1"));
        let held = loaded
            .sessions
            .iter()
            .find(|x| x.agent.id == "codex:held-1");
        assert_eq!(held.map(|x| x.agent.group), Some(AgentGroup::Working));
    }

    #[test]
    fn a_row_the_daemon_adds_keeps_its_own_transcript_unless_it_is_elsewhere() {
        let s = crate::testutil::Scratch::new("loader-old-codex");
        terminal_world(&s);
        let line = "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"Old question\"}]}}\n";
        let file = s.write("archive/rollout-old-1.jsonl", line);
        let mut loader = Loader::new(DataRoot::fixture(s.path()));
        let mut row = loader.load(None, 1_000).sessions[0].agent.clone();
        row.id = "codex:old-1".into();
        row.transcript_path = Some(file.to_string_lossy().into_owned());
        let mut live = ToolLive::default();
        live.rows.insert(row.id.clone(), Some(row.clone()));
        let loaded = loader.load_live(Some("codex:old-1"), None, &live, 2_000);
        let found = |loaded: &Loaded| {
            loaded
                .sessions
                .iter()
                .find(|session| session.agent.id == "codex:old-1")
                .and_then(|session| session.transcript.clone())
        };
        assert_eq!(found(&loaded), Some(file.clone()));
        assert_eq!(loaded.conversation.items.len(), 1);

        row.node = Some(notchling_engine::sessions::NodeRef {
            id: "00000000000000a1".into(),
            name: "m1".into(),
            online: true,
        });
        live.rows.insert(row.id.clone(), Some(row));
        let elsewhere = loader.load_live(Some("codex:old-1"), None, &live, 3_000);
        assert_eq!(found(&elsewhere), None, "another node's file isn't ours");
    }
}
