use super::backend::BridgeBackend;
use super::foreign::{self, AcpPermission, ForeignRow, PermissionOption};
use super::live::*;
use super::model::*;
use super::router::{Router, RouterParts};
use super::test_support::{
    error_code, permission, MemoryAudit, MemoryCodes, MemoryDevices, MemoryLimiter, RecordingIo,
    NOW_MS,
};
use super::wire::BridgeFailure;
use notchling_engine::catalog::{Catalog, Tool};
use notchling_engine::sessions::testutil::TempDir;
use notchling_engine::transcript::model::{ChatItem, Conversation, ItemKind, ToolCall, ToolKind};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

fn transcript(dir: &TempDir) -> String {
    let lines = [
        r#"{"type":"user","uuid":"u1","timestamp":"2026-11-01T09:40:00Z","message":{"role":"user","content":"Fix the crash"}}"#,
        r#"{"type":"assistant","effort":"xhigh","uuid":"a1","timestamp":"2026-11-01T09:41:00Z","message":{"id":"msg_1","role":"assistant","model":"claude-opus-5-5","content":[{"type":"text","text":"  The crash was a nil optional.\n"}],"usage":{"input_tokens":50000,"cache_read_input_tokens":1000,"output_tokens":1000}}}"#,
        r#"{"type":"assistant","uuid":"a2","timestamp":"2026-11-01T09:42:00Z","message":{"id":"msg_2","role":"assistant","model":"claude-opus-5-5","content":[{"type":"tool_use","id":"toolu_1","name":"Edit","input":{"file_path":"/src/app/main.swift","old_string":"a","new_string":"b"}}]}}"#,
    ];
    dir.write("projects/app/s1.jsonl", &(lines.join("\n") + "\n"))
        .to_string_lossy()
        .into_owned()
}

fn claude(path: Option<String>, state: SessionState) -> Session {
    let mut s = Session::new("s1", "Fix", "/src/app", Control::ConsolePty, state);
    s.status_updated_ms = NOW_MS;
    s.transcript_path = path;
    s
}

#[test]
fn enrich_adds_activity_the_newest_reply_and_facts() {
    let dir = TempDir::new("bridge-enrich");
    let limits = vec![Limit {
        label: "5h".into(),
        percent: 42.0,
        resets_at: None,
    }];
    let mut session = claude(Some(transcript(&dir)), SessionState::Running);
    let catalog = Catalog::built_in();
    enrich(&mut session, &limits, NOW_MS, &|m| {
        catalog.context_window(Tool::Claude, m)
    });
    assert_eq!(session.activity.as_deref(), Some("Editing main.swift"));
    let last = session.last_message.clone().expect("last message");
    assert_eq!(last.text, "The crash was a nil optional.");
    let facts = session.facts.expect("facts");
    assert_eq!(facts.context_tokens, Some(52_000));
    assert_eq!(facts.context_window, Some(400_000));
    assert_eq!(facts.model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(facts.effort.as_deref(), Some("xhigh"));
    assert_eq!(facts.limits, limits);
}

fn no_window(_: &str) -> Option<u64> {
    None
}

#[test]
fn the_phones_context_window_is_the_catalogs() {
    let dir = TempDir::new("bridge-enrich-window");
    let catalog = Catalog::load(&dir.write(
        "catalog.json",
        r#"{"claude": {"windows": {"claude-opus-5-5": 1000000}}}"#,
    ));
    let world = FakeSources {
        claude: vec![claude(Some(transcript(&dir)), SessionState::Running)],
        catalog,
        clock: Mutex::new(NOW_MS),
        ..FakeSources::default()
    };
    let want = world
        .catalog
        .context_window(Tool::Claude, "claude-opus-5-5")
        .map(|w| w as i64);
    assert_eq!(want, Some(1_000_000));
    let backend = LiveBackend::new(world, RecordingActing::default());
    let session = backend
        .sessions()
        .into_iter()
        .find(|s| s.id == "s1")
        .expect("the session");
    assert_eq!(session.facts.expect("facts").context_window, want);
    let none = Catalog::default();
    let mut other = claude(Some(transcript(&dir)), SessionState::Running);
    enrich(&mut other, &[], NOW_MS, &|m| {
        none.context_window(Tool::Claude, m)
    });
    assert_eq!(other.facts.expect("facts").context_window, None);
}

#[test]
fn enrich_leaves_quiet_exited_and_other_tools_alone() {
    let dir = TempDir::new("bridge-enrich-skip");
    let path = Some(transcript(&dir));
    let mut quiet = claude(path.clone(), SessionState::Running);
    quiet.status_updated_ms = NOW_MS - 7.0 * 3_600_000.0;
    let mut exited = claude(path.clone(), SessionState::Exited);
    let mut codex = claude(path.clone(), SessionState::Running);
    codex.tool = "codex".into();
    for session in [&mut quiet, &mut exited, &mut codex] {
        enrich(session, &[], NOW_MS, &no_window);
        assert_eq!(
            (
                session.activity.clone(),
                session.facts.clone(),
                session.last_message.clone()
            ),
            (None, None, None)
        );
    }
    let mut done = claude(path, SessionState::Done);
    enrich(&mut done, &[], NOW_MS, &no_window);
    assert_eq!(
        done.activity, None,
        "only a running session says what it's doing"
    );
    assert!(done.facts.is_some());
}

#[derive(Default)]
struct FakeSources {
    claude: Vec<Session>,
    rows: Vec<ForeignRow>,
    removed: Vec<ForeignRow>,
    live: ForeignLive,
    clock: Mutex<f64>,
    catalog: Catalog,
}

impl Sources for FakeSources {
    fn claude_sessions(&self) -> Vec<Session> {
        self.claude.clone()
    }
    fn context_window(&self, model: &str) -> Option<u64> {
        self.catalog.context_window(Tool::Claude, model)
    }
    fn takeover_state(&self, _: &Session) -> Option<TakeoverState> {
        Some(TakeoverState::Available)
    }
    fn foreign_rows(&self) -> Vec<ForeignRow> {
        self.rows.clone()
    }
    fn removed_row(&self, id: &str) -> Option<ForeignRow> {
        self.removed.iter().find(|row| row.id == id).cloned()
    }
    fn foreign_live(&self, _: &[ForeignRow]) -> ForeignLive {
        self.live.clone()
    }
    fn commands(&self, session: &Session) -> Vec<Command> {
        vec![Command {
            name: format!("for-{}", session.id),
            description: String::new(),
            argument_hint: None,
            route: Some("message".into()),
            route_with_value: None,
            source: Some("built_in".into()),
            available: Some(true),
        }]
    }
    fn now_ms(&self) -> f64 {
        *self.clock.lock().expect("clock")
    }
}

#[derive(Default)]
struct RecordingActing {
    sent: Mutex<Vec<(String, String)>>,
    answered: Mutex<Vec<(String, PromptResponse)>>,
}

impl Acting for RecordingActing {
    fn send_message(&self, text: &str, session: &Session) -> Result<(), BridgeFailure> {
        self.sent
            .lock()
            .expect("sent")
            .push((session.id.clone(), text.into()));
        Ok(())
    }
    fn send_now(&self, _: &Session) -> Result<(), BridgeFailure> {
        Ok(())
    }
    fn respond(
        &self,
        prompt: &PendingPrompt,
        response: &PromptResponse,
    ) -> Result<(), BridgeFailure> {
        self.answered
            .lock()
            .expect("answered")
            .push((prompt.id.clone(), response.clone()));
        Ok(())
    }
    fn new_session(&self, _: &Path, _: Option<&str>) -> Result<(), BridgeFailure> {
        Ok(())
    }
    fn take_over(&self, session: &Session, _: bool) -> Result<TakeoverOutcome, BridgeFailure> {
        Ok(TakeoverOutcome {
            session_id: session.id.clone(),
            stopped_pid: None,
        })
    }
}

fn agy_world() -> FakeSources {
    let mut held = Session::new(
        "held",
        "Held",
        "/src/app",
        Control::ConsolePty,
        SessionState::NeedsInput,
    );
    held.pending = Some(permission("hook-1", "held"));
    let viewer = Session::new(
        "viewer",
        "Viewer",
        "/src/notes",
        Control::ViewOnly,
        SessionState::Running,
    );
    let row = |id: &str| ForeignRow {
        id: id.into(),
        name: format!("Row {id}"),
        project: "proj".into(),
        cwd: "/src/proj".into(),
        since_ms: NOW_MS - 60_000.0,
        working: false,
        needs_input: false,
        transcript_path: None,
        turn_failed: None,
    };
    let permission = AcpPermission {
        rpc_id: "7".into(),
        call: ToolCall::new(
            "t",
            "run_command",
            ToolKind::Shell,
            "Run command".into(),
            "make".into(),
        ),
        options: vec![PermissionOption {
            id: "a1".into(),
            name: "Allow".into(),
            kind: "allow_once".into(),
        }],
    };
    let conversation = Conversation {
        items: vec![
            ChatItem {
                id: "u".into(),
                kind: ItemKind::user("Build it"),
                date: Some(NOW_MS / 1000.0),
            },
            ChatItem {
                id: "a".into(),
                kind: ItemKind::Assistant {
                    text: "Building".into(),
                },
                date: None,
            },
        ],
        ..Conversation::default()
    };
    FakeSources {
        claude: vec![held, viewer],
        rows: vec![row("agy:A1"), row("agy:B2")],
        removed: Vec::new(),
        live: ForeignLive {
            agy_working: HashSet::from(["A1".to_string()]),
            permissions: HashMap::from([("agy:A1".to_string(), permission)]),
            conversations: HashMap::from([("agy:B2".to_string(), conversation)]),
            ..ForeignLive::default()
        },
        clock: Mutex::new(NOW_MS),
        catalog: Catalog::default(),
    }
}

#[test]
fn sessions_list_claude_and_antigravity_rows_with_their_prompts() {
    let backend = LiveBackend::new(agy_world(), RecordingActing::default());
    let sessions = backend.sessions();
    let ids: Vec<_> = sessions.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["held", "viewer", "agy:A1", "agy:B2"]);
    assert_eq!(
        sessions[0].takeover, None,
        "only view-only sessions say whether they can be taken over"
    );
    assert_eq!(sessions[1].takeover, Some(TakeoverState::Available));
    let waiting = &sessions[2];
    assert_eq!(waiting.state, SessionState::NeedsInput);
    let prompt = waiting.pending.clone().expect("permission");
    assert_eq!(prompt.id, "agy-perm:agy:A1:7");
    assert_eq!(
        sessions[3].last_message.as_ref().map(|m| m.text.as_str()),
        Some("Building")
    );

    *backend.sources.clock.lock().expect("clock") = NOW_MS + 5000.0;
    assert_eq!(
        backend.pending_prompt(&prompt.id).map(|p| p.created_ms),
        Some(prompt.created_ms)
    );
    assert_eq!(
        backend.pending_prompt("hook-1").map(|p| p.session_id),
        Some("held".to_string())
    );
    assert_eq!(
        backend.pending_prompt("agy-perm:agy:A1:8"),
        None,
        "another rpc id is gone"
    );

    let chat = backend.chat_messages("agy:B2", None).expect("chat");
    assert_eq!(chat.len(), 2);
    assert_eq!(chat[0].id, foreign::stable_uuid("agy:B2|u"));
    assert_eq!(backend.commands("agy:B2")[0].name, "for-agy:B2");
}

#[test]
fn claude_chat_comes_from_the_transcript_with_the_swift_ids() {
    let dir = TempDir::new("bridge-chat");
    let world = FakeSources {
        claude: vec![claude(Some(transcript(&dir)), SessionState::Running)],
        clock: Mutex::new(NOW_MS),
        ..FakeSources::default()
    };
    let backend = LiveBackend::new(world, ActingOff);
    let chat = backend.chat_messages("s1", None).expect("chat");
    assert!(chat.iter().any(|m| m.text == "Fix the crash"), "{chat:?}");
    assert!(chat
        .iter()
        .all(|m| m.id.len() == 36 && m.id == m.id.to_uppercase()));
    assert_eq!(
        backend.chat_messages("ghost", None).map_err(|e| e.code),
        Err(notchling_protocol::generated::ErrorCode::NotFound)
    );
}

#[test]
fn acting_goes_through_the_acting_trait() {
    let backend = LiveBackend::new(agy_world(), RecordingActing::default());
    let row = backend
        .sessions()
        .into_iter()
        .find(|s| s.id == "agy:A1")
        .expect("row");
    backend.send_message("go on", &row).expect("sent");
    let prompt = backend.pending_prompt("agy-perm:agy:A1:7").expect("prompt");
    backend
        .respond(&prompt, &PromptResponse::Allow)
        .expect("answered");
    assert_eq!(
        *backend.acting.sent.lock().expect("sent"),
        [("agy:A1".to_string(), "go on".to_string())]
    );
    assert_eq!(
        backend.acting.answered.lock().expect("answered")[0].0,
        "agy-perm:agy:A1:7"
    );
}

#[cfg(unix)]
#[test]
fn a_message_to_a_removed_session_still_reaches_it() {
    let mut world = agy_world();
    let mut removed = world.rows[1].clone();
    removed.id = "agy:C3".into();
    world.removed = vec![removed];
    let backend = Arc::new(LiveBackend::new(world, RecordingActing::default()));
    let devices = Arc::new(MemoryDevices::default());
    let dir = TempDir::new("bridge-removed");
    let hub = Arc::new(super::hub::Hub::new());
    let router = Router::new(RouterParts {
        backend: backend.clone(),
        devices: devices.clone(),
        codes: Arc::new(MemoryCodes::default()),
        limiter: Arc::new(MemoryLimiter::default()),
        audit: Arc::new(MemoryAudit::default()),
        hub: Arc::clone(&hub),
        home: dir.root().to_path_buf(),
        images_dir: dir.path("images"),
        now_ms: Arc::new(|| NOW_MS),
    });
    let (_, token) =
        super::backend::Devices::register(devices.as_ref(), "phone", "ios").expect("register");
    let io = Arc::new(RecordingIo::default());
    let connection = hub.connect("192.168.1.20", false, io.clone());
    let ask = |request: serde_json::Value| {
        router.handle(&connection, &request.to_string());
        io.last_json()
    };
    ask(serde_json::json!({"id": 1, "op": "hello", "token": token}));
    let reply = ask(serde_json::json!(
        {"id": 2, "op": "session.message", "sessionId": "agy:C3", "text": "go on"}));
    assert_eq!(error_code(&reply), None, "{reply}");
    let reply = ask(serde_json::json!(
        {"id": 3, "op": "session.message", "sessionId": "agy:ZZ", "text": "no"}));
    assert_eq!(error_code(&reply), Some("not_found"), "{reply}");
    assert_eq!(
        *backend.acting.sent.lock().expect("sent"),
        [("agy:C3".to_string(), "go on".to_string())]
    );
    assert!(backend.sessions().iter().all(|s| s.id != "agy:C3"));
}

#[cfg(unix)]
#[test]
fn with_acting_off_the_router_refuses_and_nothing_is_audited() {
    let backend: Arc<dyn BridgeBackend> = Arc::new(LiveBackend::new(agy_world(), ActingOff));
    let devices = Arc::new(MemoryDevices::default());
    let audit = Arc::new(MemoryAudit::default());
    let hub = Arc::new(super::hub::Hub::new());
    let dir = TempDir::new("bridge-off");
    let router = Router::new(RouterParts {
        backend,
        devices: devices.clone(),
        codes: Arc::new(MemoryCodes::default()),
        limiter: Arc::new(MemoryLimiter::default()),
        audit: audit.clone(),
        hub: Arc::clone(&hub),
        home: dir.root().to_path_buf(),
        images_dir: dir.path("images"),
        now_ms: Arc::new(|| NOW_MS),
    });
    let (_, token) =
        super::backend::Devices::register(devices.as_ref(), "phone", "ios").expect("register");
    let io = Arc::new(RecordingIo::default());
    let connection = hub.connect("192.168.1.20", false, io.clone());
    router.handle(
        &connection,
        &format!(r#"{{"id":1,"op":"hello","token":"{token}"}}"#),
    );
    for request in [
        r#"{"id":2,"op":"session.message","sessionId":"held","text":"hi"}"#,
        r#"{"id":3,"op":"session.sendNow","sessionId":"held"}"#,
        r#"{"id":4,"op":"prompt.answer","requestId":"hook-1","allow":true}"#,
        r#"{"id":5,"op":"session.takeover","sessionId":"viewer"}"#,
    ] {
        router.handle(&connection, request);
        let reply = io.last_json();
        assert_eq!(error_code(&reply), Some("invalid"), "{request}");
        assert_eq!(reply["error"]["message"], ACTING_OFF);
    }
    let cwd = dir.root().to_string_lossy();
    router.handle(
        &connection,
        &format!(r#"{{"id":6,"op":"session.new","cwd":"{cwd}"}}"#),
    );
    assert_eq!(io.last_json()["error"]["message"], ACTING_OFF);
    assert!(audit.recent().is_empty());
    router.handle(&connection, r#"{"id":7,"op":"sessions.list"}"#);
    assert_eq!(
        io.last_json()["data"]["sessions"].as_array().map(Vec::len),
        Some(4)
    );
}

#[test]
fn recent_project_folder_names_decode() {
    let existing: HashSet<&str> = [
        "/Users",
        "/Users/me",
        "/Users/me/my-app",
        "/Users/me/docs",
        "/Users/me/docs/tools",
    ]
    .into();
    let exists = |p: &str| existing.contains(p);
    assert_eq!(
        decode_project_dir("-Users-me-my-app", &exists).as_deref(),
        Some("/Users/me/my-app")
    );
    assert_eq!(
        decode_project_dir("-Users-me-docs-tools", &exists).as_deref(),
        Some("/Users/me/docs/tools")
    );
    assert_eq!(decode_project_dir("-Users-me-gone", &exists), None);
    assert_eq!(decode_project_dir("no-leading-dash", &exists), None);

    let mut old = Session::new(
        "a",
        "a",
        "/Users/me/docs",
        Control::ViewOnly,
        SessionState::Done,
    );
    old.status_updated_ms = 1.0;
    let mut new = Session::new(
        "b",
        "b",
        "/Users/me/my-app",
        Control::ViewOnly,
        SessionState::Done,
    );
    new.status_updated_ms = 2.0;
    let gone = Session::new("c", "c", "/nowhere", Control::ViewOnly, SessionState::Done);
    assert_eq!(
        recent_projects(&[old, gone, new], None, 30, &exists),
        ["/Users/me/my-app", "/Users/me/docs"]
    );
}

#[test]
fn recent_projects_leave_out_folders_of_another_machine() {
    let exists = |p: &str| p == "/srv/api" || p == "/Users/me/docs";
    let mut remote = Session::new(
        "00000000000000a1/j1",
        "j1",
        "/srv/api",
        Control::ViewOnly,
        SessionState::Done,
    );
    remote.node = Some(SessionNode {
        id: "00000000000000a1".into(),
        name: "build-box".into(),
        online: true,
    });
    remote.status_updated_ms = 9.0;
    let mine = Session::new(
        "a",
        "a",
        "/Users/me/docs",
        Control::ViewOnly,
        SessionState::Done,
    );
    assert_eq!(
        recent_projects(&[remote, mine], None, 30, &exists),
        ["/Users/me/docs"],
        "a path that exists here by chance is still the other machine's"
    );
}

fn notchling_world(dir: &TempDir, working: bool) -> FakeSources {
    let lines = [
        r#"{"v":1,"t":"meta","ts":1796420000000,"id":"5a1b0001","cwd":"/work/demo","endpoint":"local-qwen","api":"openai","model":"qwen3.5-9b","mode":"ask","agent":"2.4.0"}"#,
        r#"{"v":1,"t":"user","ts":1796420001000,"id":"u1","text":"Fix the failing test","source":"terminal"}"#,
        r#"{"v":1,"t":"assistant","ts":1796420003000,"id":"a1","turn":1,"blocks":[{"type":"text","text":"I will read the test."},{"type":"tool_use","id":"call_read","name":"Read","input":{"file_path":"/work/demo/parser_test.rs"}}]}"#,
        r#"{"v":1,"t":"tool_result","ts":1796420003100,"call":"call_read","id":"r1","content":[{"type":"text","text":"fn parses() {}"}],"error":false,"ms":3}"#,
        r#"{"v":1,"t":"assistant","ts":1796420010000,"id":"a2","turn":1,"blocks":[{"type":"text","text":"One test still fails."}]}"#,
    ];
    let path = dir.write(
        "sessions/2026/12/05/5a1b0001.jsonl",
        &(lines.join("\n") + "\n"),
    );
    FakeSources {
        rows: vec![ForeignRow {
            id: "notchling:5a1b0001".into(),
            name: "Fix the failing test".into(),
            project: "demo".into(),
            cwd: "/work/demo".into(),
            since_ms: NOW_MS - 60_000.0,
            working,
            needs_input: false,
            transcript_path: Some(path.to_string_lossy().into_owned()),
            turn_failed: None,
        }],
        clock: Mutex::new(NOW_MS),
        ..FakeSources::default()
    }
}

#[test]
fn a_compacting_notchling_session_stays_done_so_nothing_is_announced_as_finished() {
    let dir = TempDir::new("bridge-notchling-compacting");
    let mut world = notchling_world(&dir, false);
    world.live.compacting = HashSet::from(["notchling:5a1b0001".to_string()]);
    let backend = LiveBackend::new(world, RecordingActing::default());
    let session = &backend.sessions()[0];
    assert_eq!(session.state, SessionState::Done);
    assert_eq!(session.to_wire().compacting, Some(true));
}

#[test]
fn a_notchling_agent_session_is_listed_with_its_last_reply() {
    let dir = TempDir::new("bridge-notchling-list");
    let backend = LiveBackend::new(notchling_world(&dir, false), RecordingActing::default());
    let sessions = backend.sessions();
    assert_eq!(sessions.len(), 1);
    let session = &sessions[0];
    assert_eq!(session.id, "notchling:5a1b0001");
    assert_eq!(session.tool, "notchling");
    assert_eq!(session.control, Control::Job("notchling:5a1b0001".into()));
    assert_eq!(session.state, SessionState::Done);
    assert_eq!(
        session.last_message.as_ref().map(|m| m.text.as_str()),
        Some("One test still fails.")
    );
    assert_eq!(
        session.facts.as_ref().and_then(|f| f.model.as_deref()),
        Some("qwen3.5-9b")
    );
    assert_eq!(
        backend.commands("notchling:5a1b0001")[0].name,
        "for-notchling:5a1b0001"
    );
}

#[test]
fn a_running_notchling_agent_session_says_running() {
    let dir = TempDir::new("bridge-notchling-running");
    let backend = LiveBackend::new(notchling_world(&dir, true), RecordingActing::default());
    assert_eq!(backend.sessions()[0].state, SessionState::Running);
}

#[test]
fn a_notchling_agent_chat_shows_its_messages_and_tool_calls() {
    let dir = TempDir::new("bridge-notchling-chat");
    let backend = LiveBackend::new(notchling_world(&dir, false), RecordingActing::default());
    let chat = backend
        .chat_messages("notchling:5a1b0001", None)
        .expect("chat");
    let texts: Vec<&str> = chat.iter().map(|m| m.text.as_str()).collect();
    assert!(texts.contains(&"Fix the failing test"), "{texts:?}");
    assert!(texts.contains(&"One test still fails."), "{texts:?}");
    let tools = chat
        .iter()
        .find(|m| m.role == notchling_protocol::generated::ChatRole::Tools)
        .expect("a tools message");
    let steps = tools.steps.as_ref().expect("steps");
    assert_eq!(steps[0].name, "Read");
    assert_eq!(steps[0].output.as_deref(), Some("fn parses() {}"));
    assert_eq!(
        backend
            .chat_messages("notchling:missing", None)
            .map_err(|e| e.code),
        Err(notchling_protocol::generated::ErrorCode::NotFound)
    );
}

#[test]
fn a_session_whose_folder_is_missing_says_so_on_the_wire_and_the_others_do_not() {
    let dir = TempDir::new("bridge-folder-gone");
    dir.write("kept/x", "x");
    let there = dir.path("kept").to_string_lossy().into_owned();
    let missing = dir.path("deleted").to_string_lossy().into_owned();
    let mut kept = Session::new(
        "kept",
        "Kept",
        &there,
        Control::ConsolePty,
        SessionState::Done,
    );
    let mut gone = Session::new(
        "gone",
        "Gone",
        &missing,
        Control::ViewOnly,
        SessionState::Done,
    );
    let mut remote = Session::new(
        "far",
        "Far",
        &missing,
        Control::ViewOnly,
        SessionState::Done,
    );
    remote.node = Some(SessionNode {
        id: "m2".into(),
        name: "m2".into(),
        online: true,
    });
    for session in [&mut kept, &mut gone, &mut remote] {
        session.status_updated_ms = NOW_MS;
    }
    let world = FakeSources {
        claude: vec![kept, gone, remote],
        clock: Mutex::new(NOW_MS),
        ..FakeSources::default()
    };
    let backend = LiveBackend::new(world, ActingOff);
    let wire: Vec<_> = backend.sessions().iter().map(Session::to_wire).collect();
    assert_eq!(wire[0].folder_gone, None);
    assert_eq!(wire[1].folder_gone, Some(true));
    assert_eq!(wire[2].folder_gone, None);
    let json = serde_json::to_value(&wire[1]).expect("json");
    assert_eq!(json["folderGone"], serde_json::json!(true));
    assert!(serde_json::to_value(&wire[0])
        .expect("json")
        .get("folderGone")
        .is_none());
}

#[test]
fn a_phone_message_a_picture_and_a_permission_reach_a_notchling_session() {
    let mut world = agy_world();
    let permission = world.live.permissions["agy:A1"].clone();
    let row = ForeignRow {
        id: "notchling:N1".into(),
        ..world.rows[0].clone()
    };
    world.rows.push(row);
    world
        .live
        .permissions
        .insert("notchling:N1".into(), permission);
    let backend = Arc::new(LiveBackend::new(world, RecordingActing::default()));
    let devices = Arc::new(MemoryDevices::default());
    let hub = Arc::new(super::hub::Hub::new());
    let dir = TempDir::new("bridge-agent");
    let router = Router::new(RouterParts {
        backend: backend.clone(),
        devices: devices.clone(),
        codes: Arc::new(MemoryCodes::default()),
        limiter: Arc::new(MemoryLimiter::default()),
        audit: Arc::new(MemoryAudit::default()),
        hub: Arc::clone(&hub),
        home: dir.root().to_path_buf(),
        images_dir: dir.path("phone images"),
        now_ms: Arc::new(|| NOW_MS),
    });
    let (_, token) =
        super::backend::Devices::register(devices.as_ref(), "phone", "ios").expect("register");
    let io = Arc::new(RecordingIo::default());
    let connection = hub.connect("192.168.1.20", false, io.clone());
    let ask = |request: serde_json::Value| {
        router.handle(&connection, &request.to_string());
        io.last_json()
    };
    ask(serde_json::json!({"id": 1, "op": "hello", "token": token}));

    let reply = ask(serde_json::json!(
        {"id": 2, "op": "session.message", "sessionId": "notchling:N1", "text": "go on"}));
    assert_eq!(error_code(&reply), None, "{reply}");
    let reply = ask(serde_json::json!(
        {"id": 3, "op": "session.message", "sessionId": "viewer", "text": "no"}));
    assert_eq!(error_code(&reply), Some("view_only"), "{reply}");

    let shown = backend
        .sessions()
        .into_iter()
        .find(|s| s.id == "notchling:N1")
        .and_then(|s| s.pending)
        .expect("the permission is on the row");
    assert_eq!(shown.id, "notchling-perm:notchling:N1:7");
    let reply = ask(serde_json::json!(
        {"id": 4, "op": "prompt.answer", "requestId": shown.id, "allow": false}));
    assert_eq!(error_code(&reply), None, "{reply}");
    assert_eq!(
        *backend.acting.answered.lock().expect("answered"),
        [(shown.id.clone(), PromptResponse::Deny)]
    );

    let begun = ask(serde_json::json!(
        {"id": 5, "op": "session.image.begin", "sessionId": "notchling:N1", "bytes": 4, "caption": "look"}));
    let upload = begun["data"]["uploadId"].clone();
    ask(serde_json::json!(
        {"id": 6, "op": "session.image.chunk", "uploadId": upload, "seq": 0, "data": "/9j/4A=="}));
    let reply = ask(serde_json::json!({"id": 7, "op": "session.image.end", "uploadId": upload}));
    assert_eq!(error_code(&reply), None, "{reply}");

    let sent = backend.acting.sent.lock().expect("sent").clone();
    assert_eq!(sent[0], ("notchling:N1".to_string(), "go on".to_string()));
    let (caption, path) = sent[1].1.split_once("\n\n").expect("its own paragraph");
    assert_eq!(caption, "look");
    assert!(
        path.starts_with('\'') && path.ends_with(".jpg'"),
        "quoted as Chat quotes it: {path}"
    );
}

#[test]
fn command_list_answers_for_every_tool() {
    let dir = TempDir::new("bridge-commands-every-tool");
    let codex_path = dir.path("codex.jsonl");
    std::fs::write(&codex_path, "").expect("codex file");
    let agy_path = dir.path("agy.jsonl");
    std::fs::write(&agy_path, "").expect("agy file");
    let mut world = notchling_world(&dir, false);
    world.claude = vec![Session::new(
        "claude-1",
        "c",
        "/work",
        Control::Job("job-1".into()),
        SessionState::Done,
    )];
    world.rows.push(ForeignRow {
        id: "codex:C1".into(),
        name: "Codex".into(),
        project: "demo".into(),
        cwd: "/work/demo".into(),
        since_ms: NOW_MS,
        working: false,
        needs_input: false,
        transcript_path: Some(codex_path.to_string_lossy().into_owned()),
        turn_failed: None,
    });
    world.rows.push(ForeignRow {
        id: "agy:A1".into(),
        name: "Agy".into(),
        project: "demo".into(),
        cwd: "/work/demo".into(),
        since_ms: NOW_MS,
        working: false,
        needs_input: false,
        transcript_path: Some(agy_path.to_string_lossy().into_owned()),
        turn_failed: None,
    });
    let backend = LiveBackend::new(world, RecordingActing::default());
    for id in ["claude-1", "codex:C1", "agy:A1", "notchling:5a1b0001"] {
        let list = backend.command_list(id);
        assert_eq!(list.commands.len(), 1, "{id}");
        assert_eq!(list.commands[0].name, format!("for-{id}"));
        assert_eq!(list.commands[0].route.as_deref(), Some("message"));
        assert_eq!(list.commands[0].source.as_deref(), Some("built_in"));
        assert_eq!(list.commands[0].available, Some(true));
    }
    assert!(backend.command_list("missing").commands.is_empty());
}
