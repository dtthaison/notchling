use super::super::tests::{refused, rig_with, Rig};
use super::*;
use notchling_engine::contract::session_start::{self, Start, StartError, StartHost};
use notchling_engine::contract::Tool as ToolId;
use notchling_engine::tools::acp::fake::{FakeHandle, FakeSpawner, Responder};

fn options(model: &str, effort: &str) -> Value {
    json!([
        {"id": "model", "name": "Model", "type": "select", "currentValue": model,
         "options": [{"value": "m1", "name": "One"}, {"value": "m2", "name": "Two"}]},
        {"id": "thought_level", "name": "Thinking", "type": "select", "currentValue": effort,
         "options": [{"value": "low", "name": "Low"}, {"value": "high", "name": "High"}]}
    ])
}

fn agy(takes: bool) -> FakeSpawner {
    let responder: Responder = Arc::new(move |m: &Value, p: &FakeHandle| {
        let answer =
            |result: Value| p.push(&json!({"jsonrpc": "2.0", "id": m["id"], "result": result}));
        match m["method"].as_str() {
            Some("initialize") => answer(json!({"protocolVersion": 1})),
            Some("session/new") => {
                answer(json!({"sessionId": "fresh-1", "configOptions": options("m1", "low")}))
            }
            Some("session/set_config_option") if !takes => p.push(&json!({
                "jsonrpc": "2.0", "id": m["id"], "error": {"code": -32000, "message": "no"}
            })),
            Some("session/set_config_option") => {
                let picked = m["params"]["value"].as_str().unwrap();
                let now = match m["params"]["configId"].as_str() {
                    Some("model") => options(picked, "low"),
                    _ => options("m2", picked),
                };
                answer(json!({"configOptions": now}))
            }
            Some("session/prompt") => answer(json!({"stopReason": "end_turn"})),
            _ => {}
        }
    });
    FakeSpawner::with_responder(responder)
}

fn asked(rig: &Rig, extra: Value) -> Value {
    let mut args = json!({"draft_folder": rig.folder.to_string_lossy(), "text": "build it"});
    args.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    args
}

#[test]
fn a_check_reads_the_request_and_starts_nothing() {
    let rig = rig_with(true, agy(true), Some("/fake/agy"));
    let said = rig.call(SEND, asked(&rig, json!({"check": true}))).unwrap();
    assert_eq!(said, json!({"checked": true}));
    let home = json!({"draft_folder": "/", "text": "hi", "check": true});
    assert_eq!(refused(rig.call(SEND, home)).0, ErrorCode::BadRequest);
    assert!(rig.spawner.calls().is_empty(), "no agy was started");

    let bare = rig_with(true, agy(true), None);
    let e = bare
        .call(SEND, asked(&bare, json!({"check": true})))
        .unwrap_err();
    assert!(e.message.contains("Install Antigravity CLI"));
    assert_eq!(e.data.unwrap()["reason"], "not_installed");
}

#[test]
fn a_start_sets_its_model_and_effort_before_the_first_message() {
    let rig = rig_with(true, agy(true), Some("/fake/agy"));
    let pick = json!({"model": "m2", "effort": "high", "wait": true});
    let said = rig.call(SEND, asked(&rig, pick)).unwrap();
    assert_eq!(said, json!({"id": "agy:fresh-1", "sent": true}));
    let wrote: Vec<String> = rig
        .process()
        .written()
        .iter()
        .filter_map(|m| m["method"].as_str().map(str::to_string))
        .filter(|method| method != "initialize" && method != "session/new")
        .collect();
    assert_eq!(
        wrote,
        [
            "session/set_config_option",
            "session/set_config_option",
            "session/prompt"
        ]
    );
    assert_eq!(rig.process().requests("session/prompt").len(), 1);
}

#[test]
fn a_model_the_session_does_not_offer_ends_it_before_any_message() {
    let rig = rig_with(true, agy(true), Some("/fake/agy"));
    let e = rig
        .call(SEND, asked(&rig, json!({"model": "m9", "wait": true})))
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(rig.process().requests("session/prompt").is_empty());
    assert!(!rig.ops.runner.is_open("fresh-1"), "nothing stays open");
}

#[test]
fn the_sidecar_channel_never_starts_a_session_somewhere_else() {
    let rig = rig_with(true, agy(true), Some("/fake/agy"));
    let file = rig.root.join("settings.json");
    let mut settings = Settings::open(&file).unwrap();
    settings.set(CHANNEL_KEY, json!(SIDECAR)).unwrap();
    rig.ops.set_settings(file);
    for how in ["check", "wait"] {
        let e = rig.call(SEND, asked(&rig, json!({how: true}))).unwrap_err();
        assert!(e.message.contains("folder of its own"), "{}", e.message);
        assert_eq!(e.data.unwrap()["why"], CHANNEL_WHY);
    }
    assert!(rig.spawner.calls().is_empty());
}

impl StartHost for Rig {
    fn run(&self, op: &str, args: &Value) -> Result<Value, StartError> {
        self.call(op, args.clone())
            .map_err(|e| StartError::Host(serde_json::to_value(e).unwrap()))
    }
}

#[test]
fn the_contracts_start_runs_this_op_and_gets_the_sessions_row_id() {
    let rig = rig_with(true, agy(true), Some("/fake/agy"));
    let start = Start {
        folder: rig.folder.to_string_lossy().into_owned(),
        message: Some("build it".to_string()),
        effort: Some("high".to_string()),
        ..Start::default()
    };
    let starter = session_start::of(ToolId::Antigravity);
    starter.check(&start, &rig).unwrap();
    assert!(rig.spawner.calls().is_empty(), "a check starts nothing");
    let began = starter.start(&start, &rig).unwrap();
    assert_eq!(began.session.as_deref(), Some("agy:fresh-1"));
    assert_eq!(rig.process().requests("session/prompt").len(), 1);
}
