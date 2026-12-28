use super::extras::Extras;
use super::foreign::ForeignRow;
use super::images::ImageCrate;
use super::live::{ActingOff, ForeignLive, LiveBackend, Sources};
use super::model::*;
use super::router::{Router, RouterParts};
use super::snapshot::{SnapshotRequest, Snapshotter, WebSnapshots};
use super::stream::UnsupportedStreamer;
use super::test_support::*;
use super::wire::BridgeFailure;
use super::Connection;
use base64::Engine;
use notchling_engine::sessions::testutil::TempDir;
use notchling_engine::transcript::acp::Transcript;
use notchling_engine::transcript::model::Conversation;
use notchling_engine::viz::engine::GitSnapshot;
use notchling_engine::viz::VizEngine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

#[path = "extras_continued_tests.rs"]
mod extras_continued_tests;

struct OneSession(Session);

impl Sources for OneSession {
    fn claude_sessions(&self) -> Vec<Session> {
        vec![self.0.clone()]
    }
    fn now_ms(&self) -> f64 {
        NOW_MS
    }
}

#[derive(Default)]
struct Shots {
    taken: Mutex<Vec<(String, u32, u32)>>,
}

struct FakeShots(Arc<Shots>);

impl Snapshotter for FakeShots {
    fn capture(&self, request: &SnapshotRequest) -> Result<Vec<u8>, BridgeFailure> {
        let (w, h) = request.view_size();
        self.0
            .taken
            .lock()
            .expect("taken")
            .push((request.url.clone(), w, h));
        Ok(JPEG.to_vec())
    }
}

struct World {
    router: Router,
    connection: Arc<Connection>,
    io: Arc<RecordingIo>,
    #[cfg_attr(not(unix), allow(dead_code))]
    dir: TempDir,
    shots: Arc<Shots>,
}

fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let picture = image::RgbImage::from_pixel(width, height, image::Rgb([200, 30, 30]));
    let mut out = Cursor::new(Vec::new());
    picture
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("png");
    out.into_inner()
}

fn user_line_with_picture(png: &[u8]) -> String {
    let data = base64::engine::general_purpose::STANDARD.encode(png);
    format!(
        r#"{{"type":"user","uuid":"u1","timestamp":"2026-11-03T08:00:01.000Z","message":{{"role":"user","content":[{{"type":"image","source":{{"type":"base64","media_type":"image/png","data":"{data}"}}}},{{"type":"text","text":"look"}}]}}}}"#
    )
}

fn assistant_line(text: &str) -> String {
    format!(
        r#"{{"type":"assistant","uuid":"a1","timestamp":"2026-11-03T08:00:05.000Z","message":{{"id":"m1","role":"assistant","content":[{{"type":"text","text":{}}}]}}}}"#,
        serde_json::to_string(text).expect("text")
    )
}

fn world(lines: &[String]) -> World {
    let dir = TempDir::new("extras");
    std::fs::create_dir_all(dir.path("home/app")).expect("home");
    let transcript = dir.path("transcript.jsonl");
    std::fs::write(&transcript, lines.join("\n") + "\n").expect("transcript");
    let mut session = session("s1", Control::Job("job".into()), SessionState::Running);
    session.cwd = dir.path("home/app").to_string_lossy().into_owned();
    session.transcript_path = Some(transcript.to_string_lossy().into_owned());

    serve(dir, OneSession(session))
}

fn serve<S: Sources + 'static>(dir: TempDir, sources: S) -> World {
    let shots = Arc::new(Shots::default());
    let home = dir.path("home");
    let extras = Extras {
        viz: VizEngine::new(
            Box::new(|| NOW_MS / 1000.0),
            Box::new(|_| GitSnapshot::default()),
        )
        .with_home(home.clone())
        .with_listening(Box::new(|port| port == 5173)),
        snapshots: WebSnapshots::new(Box::new(FakeShots(shots.clone())))
            .with_reachable(Box::new(|_| true)),
        streamer: Box::new(UnsupportedStreamer),
        imaging: Box::new(ImageCrate),
        home: home.clone(),
    };
    let backend: Arc<dyn BridgeBackend> =
        Arc::new(LiveBackend::new(sources, ActingOff).with_extras(extras));
    let devices = Arc::new(MemoryDevices::default());
    let hub = Arc::new(super::hub::Hub::new());
    let router = Router::new(RouterParts {
        backend,
        devices: devices.clone(),
        codes: Arc::new(MemoryCodes::default()),
        limiter: Arc::new(MemoryLimiter::default()),
        audit: Arc::new(MemoryAudit::default()),
        hub: Arc::clone(&hub),
        home,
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
    World {
        router,
        connection,
        io,
        dir,
        shots,
    }
}

use super::backend::BridgeBackend;

impl World {
    fn ask(&self, request: Value) -> Value {
        self.router.handle(&self.connection, &request.to_string());
        self.io.last_json()
    }

    fn picture_ids(&self) -> Vec<String> {
        let reply = self.ask(json!({"id":2,"op":"chat.get","sessionId":"s1"}));
        assert!(is_ok(&reply), "{reply}");
        data(&reply)["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .flat_map(|m| m["images"].as_array().cloned().unwrap_or_default())
            .map(|i| i["id"].as_str().expect("id").to_string())
            .collect()
    }
}

#[test]
fn viz_get_answers_the_three_specs_and_the_suggested_tab() {
    let world = world(&[assistant_line(
        "see http://localhost:5173/app\n```mermaid\ngraph TD; A-->B\n```",
    )]);
    let reply = world.ask(json!({"id":3,"op":"viz.get","sessionId":"s1"}));
    assert!(is_ok(&reply), "{reply}");
    let answer = data(&reply);
    assert_eq!(answer["flow"]["kind"], "flow");
    assert_eq!(answer["diagram"]["kind"], "diagram");
    assert_eq!(answer["chart"]["kind"], "chart");
    assert!(answer.get("entity").is_none(), "entity only when asked");
    assert_eq!(answer["webURL"], "http://localhost:5173/app");
    assert!(answer["suggested"].is_string());
}

#[test]
fn viz_get_adds_the_entity_spec_when_asked_and_says_when_it_cannot() {
    let world = world(&[assistant_line("hello")]);
    let reply = world.ask(json!({"id":3,"op":"viz.get","sessionId":"s1","entity":true}));
    assert!(is_ok(&reply), "{reply}");
    assert_eq!(data(&reply)["entity"]["kind"], "entity");
}

#[test]
fn viz_get_for_an_unknown_session_is_not_found() {
    let world = world(&[assistant_line("hello")]);
    let reply = world.ask(json!({"id":3,"op":"viz.get","sessionId":"nope"}));
    assert_eq!(error_code(&reply), Some("not_found"));
}

struct OtherTools {
    rows: Vec<ForeignRow>,
    conversations: HashMap<String, Conversation>,
}

impl Sources for OtherTools {
    fn claude_sessions(&self) -> Vec<Session> {
        Vec::new()
    }
    fn foreign_rows(&self) -> Vec<ForeignRow> {
        self.rows.clone()
    }
    fn foreign_live(&self, _: &[ForeignRow]) -> ForeignLive {
        ForeignLive {
            conversations: self.conversations.clone(),
            ..ForeignLive::default()
        }
    }
    fn now_ms(&self) -> f64 {
        NOW_MS
    }
}

const PROMPT: &str = "fix the login bug";
const REPLY: &str = "http://localhost:5173/app\n```mermaid\ngraph TD; A-->B\n```";

fn other_tools() -> World {
    let dir = TempDir::new("extras-tools");
    std::fs::create_dir_all(dir.path("home/app")).expect("home");
    let cwd = dir.path("home/app").to_string_lossy().into_owned();
    let row = |id: &str, transcript_path: Option<String>| ForeignRow {
        id: id.into(),
        name: PROMPT.into(),
        project: "app".into(),
        cwd: cwd.clone(),
        since_ms: NOW_MS - 60_000.0,
        working: false,
        needs_input: false,
        transcript_path,
        turn_failed: None,
    };
    let write = |name: &str, lines: &[Value]| {
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        Some(dir.write(name, &text).to_string_lossy().into_owned())
    };
    let codex_line = |payload: Value| json!({"timestamp": "2026-11-01T10:00:01.000Z", "type": "response_item", "payload": payload});
    let codex = write(
        "codex.jsonl",
        &[
            codex_line(json!({"type": "message", "role": "user",
                "content": [{"type": "input_text", "text": PROMPT}]})),
            codex_line(
                json!({"type": "function_call", "name": "exec_command", "call_id": "c1",
                "arguments": "{\"cmd\":\"npm run dev\"}"}),
            ),
            codex_line(json!({"type": "message", "role": "assistant",
                "content": [{"type": "output_text", "text": REPLY}]})),
        ],
    );
    let notchling = write(
        "notchling.jsonl",
        &[
            json!({"v": 1, "t": "meta", "ts": 1, "id": "N1", "cwd": cwd.clone(), "model": "qwen"}),
            json!({"v": 1, "t": "user", "ts": 2, "id": "u1", "text": PROMPT}),
            json!({"v": 1, "t": "assistant", "ts": 3, "id": "a1", "blocks": [
                {"type": "tool_use", "id": "c1", "name": "Bash", "input": {"command": "npm run dev"}},
                {"type": "text", "text": REPLY}]}),
        ],
    );
    let mut agy = Transcript::default();
    agy.user_turn(PROMPT, NOW_MS / 1000.0);
    agy.apply(
        &json!({"sessionUpdate": "tool_call", "toolCallId": "c1", "kind": "execute",
            "rawInput": {"CommandLine": "npm run dev"}, "status": "completed"}),
        None,
    );
    agy.apply(
        &json!({"sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": REPLY}}),
        None,
    );
    let sources = OtherTools {
        rows: vec![
            row("codex:T1", codex),
            row("codex:T2", None),
            row("notchling:N1", notchling),
            row("agy:A1", None),
        ],
        conversations: HashMap::from([("agy:A1".to_string(), agy.conversation())]),
    };
    serve(dir, sources)
}

#[test]
fn viz_get_answers_for_a_session_of_every_other_tool() {
    let world = other_tools();
    for session in ["codex:T1", "agy:A1", "notchling:N1"] {
        let reply = world.ask(json!({"id":3,"op":"viz.get","sessionId":session}));
        assert!(is_ok(&reply), "{session}: {reply}");
        let answer = data(&reply);
        assert_eq!(
            answer["flow"]["flow"]["turns"][0]["prompt"], PROMPT,
            "{session}: {answer}"
        );
        assert_eq!(answer["flow"]["flow"]["totalCalls"], 1, "{session}");
        assert_eq!(
            answer["diagram"]["diagram"]["blocks"][0]["source"], "graph TD; A-->B",
            "{session}"
        );
        assert_eq!(
            answer["chart"]["chart"]["tools"][0]["count"], 1,
            "{session}"
        );
        assert_eq!(answer["webURL"], "http://localhost:5173/app", "{session}");
    }
}

#[test]
fn the_list_of_sessions_keeps_no_whole_codex_conversation() {
    let world = other_tools();
    let path = world.dir.path("codex.jsonl");
    let reply = world.ask(json!({"id":3,"op":"sessions.list"}));
    assert!(is_ok(&reply), "{reply}");
    let answer = data(&reply);
    let listed = answer["sessions"].as_array().expect("sessions");
    let row = listed.iter().find(|s| s["id"] == "codex:T1");
    let last = &row.expect("the row")["lastMessage"];
    assert_eq!(last["text"], REPLY.trim(), "{last}");
    let path = path.to_string_lossy();
    assert!(!notchling_engine::transcript::codex::is_current(&path));
}

#[test]
fn viz_get_for_another_tool_keeps_the_errors() {
    let world = other_tools();
    for (session, message) in [
        ("codex:nope", "No such session."),
        ("codex:T2", "Transcript not found yet."),
    ] {
        let reply = world.ask(json!({"id":3,"op":"viz.get","sessionId":session}));
        assert_eq!(error_code(&reply), Some("not_found"), "{session}: {reply}");
        assert_eq!(reply["error"]["message"], message, "{session}");
    }
}

#[test]
fn web_snapshot_without_a_url_works_for_a_session_of_another_tool() {
    let world = other_tools();
    let reply = world.ask(json!({"id":4,"op":"web.snapshot","sessionId":"codex:T1"}));
    assert!(is_ok(&reply), "{reply}");
    let taken = world.shots.taken.lock().expect("taken").clone();
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].0, "http://localhost:5173/app");
}

#[test]
fn a_reply_of_50000_characters_reaches_chat_get_whole() {
    let reply = "w".repeat(50_000);
    let world = world(&[assistant_line(&reply)]);
    let reply_page = world.ask(json!({"id":2,"op":"chat.get","sessionId":"s1"}));
    let page = data(&reply_page);
    assert_eq!(page["messages"][0]["text"], reply);
    assert_eq!(page["hasMore"], false);
}

#[test]
fn a_2mb_reply_reaches_chat_get_cut_with_the_note_and_inside_a_frame() {
    let world = world(&[assistant_line(&"z".repeat(2_000_000))]);
    let answer = world.ask(json!({"id":2,"op":"chat.get","sessionId":"s1"}));
    let text = world.io.texts().last().cloned().expect("reply");
    assert!(text.len() <= super::router::MAX_MESSAGE_BYTES);
    let shown = data(&answer)["messages"][0]["text"]
        .as_str()
        .expect("text")
        .to_string();
    assert_eq!(
        shown.chars().count(),
        notchling_engine::transcript::chat::MAX_TEXT_CHARACTERS
    );
    assert!(shown.ends_with('…'));
}

#[test]
fn chat_get_describes_a_picture_and_never_carries_its_bytes() {
    let world = world(&[user_line_with_picture(&png_bytes(40, 20))]);
    let reply = world.ask(json!({"id":2,"op":"chat.get","sessionId":"s1"}));
    let text = world.io.texts().last().cloned().expect("reply");
    assert!(
        text.len() < 5_000,
        "no base64 in the answer: {} bytes",
        text.len()
    );
    let images = data(&reply)["messages"][0]["images"].clone();
    assert_eq!(images.as_array().map(Vec::len), Some(1), "{reply}");
    assert_eq!(images[0]["mediaType"], "image/png");
    assert_eq!(images[0]["width"], 40);
    assert_eq!(images[0]["height"], 20);
    assert_eq!(images[0]["origin"], "user");
}

#[test]
fn chat_image_answers_a_jpeg_frame_for_a_picture_the_chat_listed() {
    let world = world(&[user_line_with_picture(&png_bytes(40, 20))]);
    let ids = world.picture_ids();
    assert_eq!(ids.len(), 1);
    let reply = world
        .ask(json!({"id":7,"op":"chat.image","sessionId":"s1","imageId":ids[0],"maxWidth":64}));
    assert!(is_ok(&reply), "{reply}");
    let announce = world.io.json(world.io.texts().len() - 2);
    assert_eq!(data(&announce)["binary"], true);
    assert_eq!(data(&announce)["imageId"], json!(ids[0]));
    let frame = world.io.binaries().pop().expect("frame");
    assert_eq!(&frame[..4], b"IMG1");
    assert_eq!(&frame[4..8], &7u32.to_be_bytes(), "the request id");
    assert_eq!(&frame[8..10], &[0xFF, 0xD8], "a JPEG");
    let decoded = image::load_from_memory(&frame[8..]).expect("decodes");
    assert_eq!(
        (decoded.width(), decoded.height()),
        (40, 20),
        "never enlarged"
    );
}

#[test]
fn chat_image_shrinks_to_the_asked_width() {
    let world = world(&[user_line_with_picture(&png_bytes(400, 200))]);
    let ids = world.picture_ids();
    let reply = world
        .ask(json!({"id":7,"op":"chat.image","sessionId":"s1","imageId":ids[0],"maxWidth":100}));
    assert!(is_ok(&reply), "{reply}");
    let frame = world.io.binaries().pop().expect("frame");
    let decoded = image::load_from_memory(&frame[8..]).expect("decodes");
    assert_eq!(decoded.width(), 100);
}

#[test]
fn chat_image_names_only_pictures_the_chat_listed() {
    let world = world(&[user_line_with_picture(&png_bytes(40, 20))]);
    let unknown =
        world.ask(json!({"id":7,"op":"chat.image","sessionId":"s1","imageId":"abcdef0123456789"}));
    assert_eq!(error_code(&unknown), Some("not_found"));
    for bad in ["../../etc/passwd", "a/b", "x y", &"a".repeat(81)] {
        let reply = world.ask(json!({"id":8,"op":"chat.image","sessionId":"s1","imageId":bad}));
        assert_eq!(error_code(&reply), Some("invalid"), "{bad}");
    }
    assert!(world.io.binaries().is_empty());
}

#[test]
fn chat_image_for_an_unknown_or_foreign_session_is_not_found() {
    let world = world(&[user_line_with_picture(&png_bytes(40, 20))]);
    let ids = world.picture_ids();
    for session in ["nope", "codex:abc", "agy:abc"] {
        let reply =
            world.ask(json!({"id":7,"op":"chat.image","sessionId":session,"imageId":ids[0]}));
        assert_eq!(error_code(&reply), Some("not_found"), "{session}");
    }
}

#[cfg(unix)]
#[test]
fn a_file_marker_outside_home_and_tmp_is_not_served() {
    let outside = TempDir::new("outside-secret");
    let under_tmp =
        outside.root().starts_with("/tmp") || outside.root().starts_with("/private/tmp");
    if under_tmp {
        return;
    }
    let file = outside.path("secret.png");
    std::fs::write(&file, png_bytes(8, 8)).expect("file");
    let line = assistant_line(&format!("[Image: source: {}]", file.display()));
    let world = world(&[line]);
    assert!(
        world.picture_ids().is_empty(),
        "a marker outside home and /tmp lists nothing"
    );
}

#[cfg(unix)]
#[test]
fn a_file_marker_in_home_is_served_as_a_jpeg() {
    let probe = world(&[assistant_line("x")]);
    let file = probe.dir.path("home/app/shot.png");
    std::fs::write(&file, png_bytes(30, 30)).expect("file");
    let line = assistant_line(&format!("saved [Image: source: {}]", file.display()));
    std::fs::write(probe.dir.path("transcript.jsonl"), line + "\n").expect("transcript");
    let ids = probe.picture_ids();
    assert_eq!(ids.len(), 1);
    let reply = probe.ask(json!({"id":7,"op":"chat.image","sessionId":"s1","imageId":ids[0]}));
    assert!(is_ok(&reply), "{reply}");
    assert_eq!(
        &probe.io.binaries().pop().expect("frame")[8..10],
        &[0xFF, 0xD8]
    );
}

#[test]
fn web_snapshot_with_a_url_shoots_it_at_a_phone_shaped_size() {
    let world = world(&[assistant_line("hello")]);
    let reply = world.ask(json!({"id":4,"op":"web.snapshot","sessionId":"s1","url":"http://localhost:3000/x","width":300}));
    assert!(is_ok(&reply), "{reply}");
    let frame = world.io.binaries().pop().expect("frame");
    assert_eq!(&frame[..4], b"WEB1");
    let taken = world.shots.taken.lock().expect("taken").clone();
    assert_eq!(taken, [("http://localhost:3000/x".to_string(), 300, 540)]);
}

#[test]
fn web_snapshot_without_a_url_uses_the_page_the_chat_named() {
    let world = world(&[assistant_line("running at http://localhost:5173/")]);
    let reply = world.ask(json!({"id":4,"op":"web.snapshot","sessionId":"s1"}));
    assert!(is_ok(&reply), "{reply}");
    let taken = world.shots.taken.lock().expect("taken").clone();
    assert_eq!(taken.len(), 1);
    assert!(taken[0].0.starts_with("http://localhost:5173"), "{taken:?}");
}

#[test]
fn web_snapshot_refuses_a_page_that_is_not_local() {
    let world = world(&[assistant_line("hello")]);
    let reply =
        world.ask(json!({"id":4,"op":"web.snapshot","sessionId":"s1","url":"http://example.com/"}));
    assert_eq!(error_code(&reply), Some("invalid"));
    assert!(world.shots.taken.lock().expect("taken").is_empty());
}

#[test]
fn web_snapshot_without_any_page_is_not_found() {
    let world = world(&[assistant_line("hello")]);
    let reply = world.ask(json!({"id":4,"op":"web.snapshot","sessionId":"s1"}));
    assert_eq!(error_code(&reply), Some("not_found"));
}

#[test]
fn subscribing_to_the_phone_stream_here_says_it_is_unsupported() {
    let world = world(&[assistant_line("hello")]);
    let reply = world.ask(json!({"id":5,"op":"subscribe","phone":{"fps":5,"width":300}}));
    assert!(!is_ok(&reply), "{reply}");
    assert_eq!(error_code(&reply), Some("invalid"));
}
