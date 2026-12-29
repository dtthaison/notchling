use crate::acting::Acting;
use crate::acting_ops_tests::{setup, FakeRoom};
use crate::agy_ops::AgyOps;
use crate::agy_programs::Programs;
use crate::bridge_backend::{Approvals, DaemonSources};
use crate::daemon_wiring::Ops;
use crate::every_session::{EverySession, CACHE_MS, CODEX_ROWS};
use crate::inbox_ops::InboxOps;
use crate::layout::Layout;
use crate::limits_ops_tests::TempDir;
use notchling_bridge::backend::BridgeBackend;
use notchling_bridge::live::{ActingOff, LiveBackend};
use notchling_engine::contract::flows::delegate_jobs;
use notchling_engine::delegate::options::{Options, Tool as DelegateTool};
use notchling_engine::delegate::record::{self, Delegation};
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
use notchling_engine::tools::agy::summaries::DB_NAME;
use notchling_local_api::{ops, Caller, ClientKind, ErrorCode, Handler, Tier};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) const CODEX_ID: &str = "019aaaaa-0000-7000-8000-000000000001";
pub(crate) const CODEX_CHILD_ID: &str = "019aaaaa-0000-7000-8000-000000000002";
pub(crate) const AGY_ID: &str = "c0ffee00-1111-4222-8333-444455556666";
const CODEX_JOB_ID: &str = "019aaaaa-0000-7000-8000-000000000003";

pub(crate) struct Fixture {
    pub dir: TempDir,
    pub layout: Layout,
}

fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

fn summaries_date(secs: i64) -> String {
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}.000000+00:00",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn rollout(thread: &str, parent: Option<&str>, title: &str, cwd: &str) -> String {
    let mut meta = json!({"id": thread, "cwd": cwd});
    if let Some(parent) = parent {
        meta["parent_thread_id"] = json!(parent);
        meta["thread_source"] = json!("subagent");
    }
    let lines = [
        json!({"type": "session_meta", "payload": meta}),
        json!({"type": "response_item", "payload": {
            "type": "message", "role": "user",
            "content": [{"type": "input_text", "text": title}]}}),
    ];
    lines
        .iter()
        .map(|l| l.to_string())
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

impl Fixture {
    pub(crate) fn new(tag: &str) -> Fixture {
        let dir = TempDir::new(tag);
        let layout = Layout::resolve(None, Some(dir.root().as_os_str()), || None).unwrap();
        Fixture { dir, layout }
    }

    pub(crate) fn codex(&self, thread: &str, parent: Option<&str>, title: &str) -> PathBuf {
        self.codex_in(thread, parent, title, "/work/codex-app")
    }

    pub(crate) fn codex_in(
        &self,
        thread: &str,
        parent: Option<&str>,
        title: &str,
        cwd: &str,
    ) -> PathBuf {
        let name = format!("rollout-2026-11-14T10-00-00-{thread}.jsonl");
        let path = self
            .layout
            .codex_dir()
            .join("sessions/2026/11/14")
            .join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, rollout(thread, parent, title, cwd)).unwrap();
        path
    }

    pub(crate) fn antigravity(&self, id: &str, title: &str, status: &str, age_secs: i64) {
        self.antigravity_in(id, title, status, age_secs, "/work/agy-app");
    }

    pub(crate) fn antigravity_in(
        &self,
        id: &str,
        title: &str,
        status: &str,
        age_secs: i64,
        cwd: &str,
    ) {
        let root = self.layout.antigravity_dir();
        std::fs::create_dir_all(&root).unwrap();
        let db = Connection::open(root.join(DB_NAME)).unwrap();
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS conversation_summaries (conversation_id TEXT, \
             title TEXT, preview TEXT, workspace_uris TEXT, status TEXT, \
             last_modified_time TEXT, nesting_depth INTEGER);",
        )
        .unwrap();
        let path = cwd.replace('\\', "/");
        let root = if path.starts_with('/') { "" } else { "/" };
        let uris = json!([format!("file://{root}{path}")]).to_string();
        let when = summaries_date(now_ms() / 1000 - age_secs);
        db.execute(
            "INSERT INTO conversation_summaries VALUES (?1, ?2, '', ?3, ?4, ?5, 0)",
            rusqlite::params![id, title, uris, status, when],
        )
        .unwrap();
    }

    pub(crate) fn agy_log(&self, id: &str, steps: &[Value]) {
        let path =
            notchling_engine::tools::agy::elsewhere::log_path(&self.layout.antigravity_dir(), id);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text: Vec<String> = steps.iter().map(Value::to_string).collect();
        std::fs::write(path, text.join("\n") + "\n").unwrap();
    }

    pub(crate) fn every_tool(&self) {
        self.codex(CODEX_ID, None, "Fix the codex bug");
        self.antigravity(AGY_ID, "Edit the agy file", "IDLE", 60);
    }
}

pub(crate) fn claude_agent() -> Agent {
    Agent {
        id: "job-1".into(),
        name: "Claude Code job".into(),
        project: "claude-app".into(),
        cwd: "/work/claude-app".into(),
        group: AgentGroup::Working,
        label: "Working".into(),
        detail: None,
        since_ms: now_ms(),
        target: AgentTarget::Job("job0001".into()),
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
    }
}

pub(crate) fn every_with_agy(fixture: &Fixture) -> (Arc<EverySession>, Arc<AgyOps>) {
    let every = Arc::new(EverySession::new(&fixture.layout));
    let agy = Arc::new(AgyOps::for_daemon(
        &fixture.layout,
        Arc::new(Acting::in_memory(false)),
        Arc::new(FakeRoom::default()),
    ));
    every.attach_agy(agy.clone());
    (every, agy)
}

pub(crate) fn every(fixture: &Fixture) -> Arc<EverySession> {
    every_with_agy(fixture).0
}

fn cli() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: None,
    }
}

pub(crate) fn claude_list() -> Arc<Mutex<Value>> {
    Arc::new(Mutex::new(json!([claude_agent()])))
}

pub(crate) fn sources(
    dir: &Path,
    list: Arc<Mutex<Value>>,
    every: Arc<EverySession>,
) -> DaemonSources {
    let room = Arc::new(FakeRoom::default());
    DaemonSources {
        sessions: list,
        acting: Arc::new(setup(false, &[], json!([])).ops),
        approvals: Arc::new(Approvals::new(room.clone(), Duration::from_secs(1))),
        inbox: InboxOps::new(dir.join("inbox"), room),
        work: crate::bridge_work::WorkBridge::new(),
        every,
        cluster: crate::bridge_cluster::PhoneCluster::none(),
        projects_dir: dir.join("projects"),
        gate: Default::default(),
        session_asks: Default::default(),
    }
}

#[test]
fn foreign_rows_reach_the_bridge_backend() {
    let fixture = Fixture::new("every-bridge");
    fixture.every_tool();
    let backend = LiveBackend::new(
        sources(fixture.dir.root(), claude_list(), every(&fixture)),
        ActingOff,
    );
    let listed: Vec<(String, String)> = backend
        .sessions()
        .into_iter()
        .map(|s| (s.id, s.tool))
        .collect();
    assert!(
        listed.contains(&("job-1".into(), "claude".into())),
        "{listed:?}"
    );
    assert!(
        listed.contains(&(format!("codex:{CODEX_ID}"), "codex".into())),
        "{listed:?}"
    );
    assert!(
        listed.contains(&(format!("agy:{AGY_ID}"), "agy".into())),
        "{listed:?}"
    );
}

fn ops_over(fixture: &Fixture) -> Ops {
    Ops::new(claude_list()).with_every(every(fixture))
}

fn ids(rows: &Value) -> Vec<(String, String)> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["id"].as_str().unwrap().to_string(),
                r["tool"].as_str().unwrap_or("none").to_string(),
            )
        })
        .collect()
}

#[test]
fn no_argument_lists_claude_code_only() {
    let fixture = Fixture::new("every-default");
    fixture.every_tool();
    let ops = ops_over(&fixture);
    let cached = json!([claude_agent()]);
    for args in [
        Value::Null,
        json!({}),
        json!({"tools": null}),
        json!({"tools": "claude"}),
    ] {
        let got = ops.call(&cli(), ops::SESSIONS_LIST, &args).unwrap();
        assert_eq!(got.as_array().unwrap().len(), 1, "{args}");
        assert_eq!(got[0]["id"], cached[0]["id"], "{args}");
        assert!(got[0].get("tool").is_none(), "{args}: {got}");
    }
}

#[test]
fn all_lists_every_tool_with_the_bridge_off() {
    let fixture = Fixture::new("every-all");
    fixture.every_tool();
    let ops = ops_over(&fixture);
    let (got, extras) = ops.call_with_extras(&cli(), ops::SESSIONS_LIST, &json!({"tools": "all"}));
    assert!(extras.is_empty(), "{extras:?}");
    let got = got.unwrap();
    let listed = ids(&got);
    assert!(
        listed.contains(&("job-1".into(), "claude".into())),
        "{listed:?}"
    );
    assert!(
        listed.contains(&(format!("codex:{CODEX_ID}"), "codex".into())),
        "{listed:?}"
    );
    assert!(
        listed.contains(&(format!("agy:{AGY_ID}"), "antigravity".into())),
        "{listed:?}"
    );
    let agents: Vec<Agent> = serde_json::from_value(got).unwrap();
    let codex = agents
        .iter()
        .find(|a| a.id == format!("codex:{CODEX_ID}"))
        .unwrap();
    assert_eq!(codex.name, "Fix the codex bug");
    assert_eq!(codex.cwd, "/work/codex-app");
    assert!(codex.transcript_path.is_some());
    let agy = agents
        .iter()
        .find(|a| a.id == format!("agy:{AGY_ID}"))
        .unwrap();
    assert_eq!(agy.name, "Edit the agy file");
    assert_eq!(agy.cwd, "/work/agy-app");
}

#[test]
fn an_unreadable_antigravity_app_store_leaves_the_other_store_alone() {
    let fixture = Fixture::new("every-agy-stores");
    fixture.antigravity(AGY_ID, "Edit the agy file", "IDLE", 60);
    let app =
        notchling_engine::tools::agy::app_store::root_beside(&fixture.layout.antigravity_dir());
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join(DB_NAME), "not a database").unwrap();
    let every = every(&fixture);
    let listed = |at: i64| -> Vec<String> { every.agents(at).into_iter().map(|a| a.id).collect() };
    let now = now_ms();
    assert_eq!(listed(now), vec![format!("agy:{AGY_ID}")]);
    let later = now + 20 * CACHE_MS;
    assert_eq!(listed(later), vec![format!("agy:{AGY_ID}")]);
}

#[test]
fn a_codex_child_is_not_listed() {
    let fixture = Fixture::new("every-child");
    fixture.codex(CODEX_ID, None, "The parent");
    fixture.codex(CODEX_CHILD_ID, Some(CODEX_ID), "A child task");
    let every = every(&fixture);
    let listed: Vec<String> = every.agents(now_ms()).into_iter().map(|a| a.id).collect();
    assert_eq!(listed, vec![format!("codex:{CODEX_ID}")]);
    let rows: Vec<String> = every.rows(now_ms()).into_iter().map(|r| r.id).collect();
    assert_eq!(rows, listed);
}

#[test]
fn a_running_antigravity_row_is_working() {
    let fixture = Fixture::new("every-running");
    fixture.antigravity(AGY_ID, "Busy", "RUNNING", 30);
    let rows = every(&fixture).rows(now_ms());
    assert_eq!(rows.len(), 1);
    assert!(rows[0].working);
    assert_eq!(rows[0].project, "agy-app");
}

#[test]
fn the_rows_are_cached_for_a_moment() {
    let fixture = Fixture::new("every-cache");
    fixture.codex(CODEX_ID, None, "First");
    let every = every(&fixture);
    let now = now_ms();
    assert_eq!(every.rows(now).len(), 1);
    fixture.codex(CODEX_CHILD_ID, None, "Second");
    assert_eq!(every.rows(now + CACHE_MS - 1).len(), 1);
    assert_eq!(every.rows(now + CACHE_MS).len(), 2);
}

#[test]
fn a_machine_without_the_tools_lists_nothing() {
    let fixture = Fixture::new("every-none");
    let every = every(&fixture);
    assert!(every.rows(now_ms()).is_empty());
    assert!(EverySession::none().rows(now_ms()).is_empty());
}

#[test]
fn an_unknown_tools_value_is_refused() {
    let fixture = Fixture::new("every-bad");
    let ops = ops_over(&fixture);
    for args in [json!({"tools": "codex"}), json!({"tools": 3})] {
        let e = ops.call(&cli(), ops::SESSIONS_LIST, &args).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest, "{args}");
    }
}

fn handed_over(fixture: &Fixture, tool: DelegateTool, session: &str) {
    let options = Options {
        tool,
        prompt: "A job".into(),
        model: None,
        effort: None,
        folder: "/work".into(),
        out: None,
        write: false,
        commands: Vec::new(),
        map: false,
        session: Some(session.into()),
        timeout: Duration::from_secs(30),
    };
    let mut record = Delegation::new("a-claude-session", "/work", &options, 1.0, 1);
    record.session = Some(session.into());
    record::write(&delegate_jobs::folder(&fixture.layout.data_dir), &record).unwrap();
}

#[test]
fn a_delegated_job_is_not_listed_for_the_phone() {
    let fixture = Fixture::new("every-job");
    fixture.codex(CODEX_ID, None, "The parent");
    fixture.codex(CODEX_CHILD_ID, None, "A job's session");
    fixture.antigravity(AGY_ID, "Its job", "IDLE", 30);
    assert_eq!(every(&fixture).rows(now_ms()).len(), 3);
    handed_over(&fixture, DelegateTool::Codex, CODEX_CHILD_ID);
    handed_over(&fixture, DelegateTool::Agy, AGY_ID);
    let every = every(&fixture);
    let listed: Vec<String> = every.rows(now_ms()).into_iter().map(|r| r.id).collect();
    assert_eq!(listed, vec![format!("codex:{CODEX_ID}")]);
    let agents: Vec<String> = every.agents(now_ms()).into_iter().map(|a| a.id).collect();
    assert_eq!(agents, listed);
}

#[test]
fn delegated_rows_are_listed_only_when_asked_and_are_marked() {
    let fixture = Fixture::new("every-delegated");
    fixture.every_tool();
    fixture.codex(CODEX_JOB_ID, None, "A handed over job");
    handed_over(&fixture, DelegateTool::Codex, CODEX_JOB_ID);
    let ops = ops_over(&fixture);
    let list = |args: Value| ops.call(&cli(), ops::SESSIONS_LIST, &args).unwrap();
    let plain = list(json!({"tools": "all"}));
    let job = format!("codex:{CODEX_JOB_ID}");
    assert!(!ids(&plain).iter().any(|(id, _)| *id == job), "{plain}");
    for args in [
        json!({"tools": "all", "delegated": false}),
        json!({"tools": "all", "delegated": null}),
    ] {
        assert_eq!(list(args).to_string(), plain.to_string());
    }
    let asked = list(json!({"tools": "all", "delegated": true}));
    let (marked, others): (Vec<Value>, Vec<Value>) = asked
        .as_array()
        .unwrap()
        .iter()
        .cloned()
        .partition(|row| row.get("delegated").is_some());
    assert_eq!(Value::Array(others).to_string(), plain.to_string());
    assert_eq!(marked.len(), 1, "{marked:?}");
    assert_eq!(marked[0]["id"], job);
    assert_eq!(marked[0]["tool"], "codex");
    assert_eq!(marked[0]["delegated"], true);
    assert!(marked[0]["transcriptPath"].is_string());
    for (asked, every) in [
        (list(json!({"tools": "others"})), &plain),
        (list(json!({"tools": "others", "delegated": true})), &asked),
    ] {
        let added: Vec<(String, String)> = ids(every)
            .into_iter()
            .filter(|(_, tool)| tool != "claude")
            .collect();
        assert!(added.len() >= 2, "{added:?}");
        assert_eq!(ids(&asked), added);
    }
    let claude = list(json!({"delegated": true}));
    assert_eq!(claude.as_array().unwrap().len(), 1, "{claude}");
    let wrong = json!({"tools": "all", "delegated": "yes"});
    let e = ops.call(&cli(), ops::SESSIONS_LIST, &wrong).unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
}

#[test]
fn a_bots_own_run_is_in_no_list_whichever_tool_ran_it() {
    let own = "/w/notchling-bots-verify/0123456789abcdef0123456789abcdef/empty";
    let fixture = Fixture::new("every-own-run");
    fixture.every_tool();
    for i in 0..CODEX_ROWS {
        let thread = format!("019bbbbb-0000-7000-8000-{i:012}");
        fixture.codex_in(&thread, None, "Classify GitHub issue 7", own);
    }
    let helper = "c0ffee00-1111-4222-8333-444455557777";
    fixture.antigravity_in(helper, "Classify GitHub issue 7", "RUNNING", 5, own);
    let ops = ops_over(&fixture);
    let got = ops
        .call(&cli(), ops::SESSIONS_LIST, &json!({"tools": "all"}))
        .unwrap();
    let mut listed: Vec<String> = ids(&got).into_iter().map(|(id, _)| id).collect();
    listed.sort();
    assert_eq!(
        listed,
        [
            format!("agy:{AGY_ID}"),
            format!("codex:{CODEX_ID}"),
            "job-1".to_string()
        ]
    );
}

#[test]
fn a_run_in_the_data_folder_is_in_no_list_and_the_same_names_elsewhere_are() {
    const HELPERS: [&str; 4] = [
        "bots/homes/personal/assistant",
        "bots/judge/j-0123456789abcdef",
        "cluster/bot-runs/homes/rmac-1-2-3",
        "checks/corrections",
    ];
    const SHOWN: [&str; 2] = ["checks/worktrees/agent-rule-1", "bots/worktrees/app/item-1"];
    let fixture = Fixture::new("every-data-run");
    let data = fixture.layout.data_dir.clone();
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join(notchling_engine::store::DB_NAME), "").unwrap();
    let mine = fixture.dir.path("mine");
    let mut n = 0;
    let mut wanted = vec!["job-1".to_string()];
    let mut run = |folder: PathBuf, shown: bool| {
        n += 1;
        let folder = folder.to_string_lossy().into_owned();
        let thread = format!("019bbbbb-0000-7000-8000-{n:012}");
        fixture.codex_in(&thread, None, "Say hello", &folder);
        let conversation = format!("c0ffee00-1111-4222-8333-{n:012}");
        fixture.antigravity_in(&conversation, "Say hello", "RUNNING", 5, &folder);
        if shown {
            wanted.push(format!("codex:{thread}"));
            wanted.push(format!("agy:{conversation}"));
        }
    };
    for place in HELPERS {
        run(data.join(place), false);
        run(mine.join(place), true);
    }
    for place in SHOWN {
        run(data.join(place), true);
    }
    let got = ops_over(&fixture)
        .call(&cli(), ops::SESSIONS_LIST, &json!({"tools": "all"}))
        .unwrap();
    let mut listed: Vec<String> = ids(&got).into_iter().map(|(id, _)| id).collect();
    listed.sort();
    wanted.sort();
    assert_eq!(listed, wanted);
}

#[test]
fn a_row_left_running_by_a_program_that_ended_is_not_working() {
    let quiet = "c0ffee00-1111-4222-8333-444455558888";
    let fixture = Fixture::new("every-ended");
    fixture.antigravity(AGY_ID, "Its agy was killed", "RUNNING", 600);
    fixture.antigravity(quiet, "Its agy thinks", "RUNNING", 600);
    let mut programs = Programs::unknown();
    programs.cli = Arc::new(|| Some(HashSet::from([quiet.to_string()])));
    let every = EverySession::with_programs(&fixture.layout, programs);
    let agents = every.agents(now_ms());
    let of = |id: &str| {
        let agent = agents.iter().find(|a| a.id == format!("agy:{id}"));
        let agent = agent.expect("a row");
        (agent.group, agent.label.as_str())
    };
    assert_eq!(of(AGY_ID), (AgentGroup::Completed, "Antigravity"));
    assert_eq!(of(quiet), (AgentGroup::Working, "Working"));
}
