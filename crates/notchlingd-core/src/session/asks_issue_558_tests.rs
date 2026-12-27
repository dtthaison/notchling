use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::agent_launch::Listed;
use crate::consent_testkit::{agent_caller, verified};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use notchling_engine::consent::ConsentStore;
use notchling_engine::contract::commands::{Command, NotLoaded, Source};
use notchling_engine::control::slash;
use notchling_locale as t;
use std::sync::Mutex;

struct Dir;

impl Directory for Dir {
    fn find(&self, id: &str) -> Option<Target> {
        Some(Target {
            id: id.to_string(),
            tool: "claude",
            folder: "/work/a".to_string(),
            name: id.to_string(),
            remote: false,
            state: TargetState::Running,
            also: Vec::new(),
        })
    }
    fn organization(&self, _folder: &str) -> String {
        "Personal".to_string()
    }
    fn trusted(&self, _tool: &str, _folder: &str) -> bool {
        true
    }
    fn real_folder(&self, folder: &str) -> Option<String> {
        Some(folder.to_string())
    }
    fn endpoint(&self, _name: &str) -> Option<Listed> {
        None
    }
    fn commands(
        &self,
        _target: &Target,
        _state: Option<&Value>,
    ) -> Option<Result<Vec<Command>, NotLoaded>> {
        Some(Ok(slash::built_ins()
            .into_iter()
            .map(|c| Command::of(c, Source::BuiltIn))
            .collect()))
    }
}

struct Rig {
    _tmp: TempDir,
    consent: Arc<ConsentOps>,
    asks: Arc<SessionAsks>,
    calls: Arc<Mutex<Vec<(String, Value)>>>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig() -> Rig {
    let tmp = TempDir::new("session-asks-558");
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = ConsentOps::with_clock(
        Arc::new(ConsentStore::in_memory_for_tests()),
        room,
        Some(inbox),
        None,
        Arc::new(now_ms),
    );
    let mut me = verified("parent");
    me.organization = Some("Personal".to_string());
    let who = Arc::new(Mutex::new(me));
    consent.bind_identity(Arc::new(move |_| who.lock().unwrap().clone()));
    consent.start();
    let calls: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
    let log = calls.clone();
    let run: Runner = Arc::new(move |op: &str, args: &Value| {
        log.lock().unwrap().push((op.to_string(), args.clone()));
        Ok(json!({"ok": true}))
    });
    let asks = SessionAsks::with_clock(
        consent.clone(),
        Arc::new(Dir),
        run,
        Arc::new(Children::in_memory()),
        Arc::new(|| true),
        Arc::new(|| 1_000),
    );
    asks.children().record(
        "kid",
        Child {
            started_by: "parent".to_string(),
            tool: "claude".to_string(),
            folder: "/work/a".to_string(),
            started_ms: 10,
            stopped_ms: None,
            stop: None,
        },
    );
    Rig {
        _tmp: tmp,
        consent,
        asks,
        calls,
    }
}

impl Rig {
    fn say(&self, args: Value) -> Result<Value, ApiError> {
        self.asks.call(&agent_caller(), ops::SESSION_SAY, &args)
    }

    fn sent(&self) -> Vec<Value> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(_, args)| args.clone())
            .collect()
    }
}

#[test]
fn a_word_the_tool_does_not_know_is_refused_with_a_reason_and_nothing_is_sent() {
    let r = rig();
    let refused = r
        .say(json!({"id": "kid", "text": "/approve c320237"}))
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::BadRequest);
    assert!(
        refused
            .message
            .starts_with("/approve is not a command of Claude Code."),
        "{}",
        refused.message
    );
    assert!(refused.message.contains("--as-text"));
    assert!(r.sent().is_empty());
}

#[test]
fn as_text_sends_the_words_as_plain_text() {
    let r = rig();
    r.say(json!({"id": "kid", "text": "/approve c320237", "asText": true}))
        .unwrap();
    assert_eq!(
        r.sent(),
        [json!({"id": "kid", "text": format!("{} /approve c320237", t::chat::slash_text_lead())})]
    );
}

#[test]
fn a_known_command_and_plain_words_go_through_unchanged() {
    let r = rig();
    r.say(json!({"id": "kid", "text": "/compact"})).unwrap();
    r.say(json!({"id": "kid", "text": "post /approve c1"}))
        .unwrap();
    assert_eq!(
        r.sent(),
        [
            json!({"id": "kid", "text": "/compact"}),
            json!({"id": "kid", "text": "post /approve c1"})
        ]
    );
}

#[test]
fn as_command_sends_an_unknown_word_as_it_is_and_both_flags_are_refused() {
    let r = rig();
    r.say(json!({"id": "kid", "text": "/approve c320237", "asCommand": true}))
        .unwrap();
    assert_eq!(r.sent(), [json!({"id": "kid", "text": "/approve c320237"})]);
    let both = r
        .say(json!({"id": "kid", "text": "/approve c1", "asCommand": true, "asText": true}))
        .unwrap_err();
    assert_eq!(both.code, ErrorCode::BadRequest);
    assert_eq!(r.sent().len(), 1);
}

#[test]
fn an_mcp_prompt_is_never_refused() {
    let r = rig();
    r.say(json!({"id": "kid", "text": "/mcp__github__review 12"}))
        .unwrap();
    assert_eq!(r.sent().len(), 1);
}
