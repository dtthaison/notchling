use super::*;
use crate::outbox_testkit::{rig, Rig, IDLE};
use notchling_engine::bridge::model::SessionState;
use notchling_engine::outbox::{State, Via};
use notchling_local_api::ApiError;

#[test]
fn answers_become_option_numbers_or_text() {
    let item = PromptQuestion {
        header: "Pick".into(),
        question: "Which?".into(),
        options: vec!["Red".into(), "Blue".into()],
        multi_select: false,
    };
    let out = answer_json(&["Blue".into(), "green".into()], &[item.clone(), item]);
    assert_eq!(out, json!([[2], "green"]));
}

const CODEX_ROW: &str = "codex:019a5c3e-aaaa-7bbb-8ccc-000000000001";
const AGY_ROW: &str = "agy:5b6c7d8e-1f2a-4b3c-8d4e-9f0a1b2c3d4e";

fn phone(r: &Rig) -> DaemonActing {
    DaemonActing {
        ops: r.acting.clone(),
        sessions: r.acting.sessions.clone(),
        cluster: crate::bridge_cluster::PhoneCluster::none(),
    }
}

fn session(control: Control) -> Session {
    Session::new("s1", "n", "/tmp/demo", control, SessionState::Running)
}

#[test]
fn phone_message_saves_row_and_answers_sent() {
    let r = rig();
    phone(&r)
        .send_message("from the phone", &session(Control::Job(IDLE.into())))
        .unwrap();
    let rows = r.ops.store().list(Some(IDLE)).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].text, "from the phone");
    assert_eq!(rows[0].via, Via::Phone);
    assert_eq!(rows[0].state, State::Queued);
}

#[test]
fn phone_message_to_codex_session_queues_row() {
    let r = rig();
    phone(&r)
        .send_message("to codex", &session(Control::Job(CODEX_ROW.into())))
        .unwrap();
    let rows = r.ops.store().list(Some(CODEX_ROW)).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].via, Via::Phone);
}

#[test]
fn phone_message_to_agy_session_queues_row() {
    let r = rig();
    r.ops.set_agy_check(Arc::new(|_| Ok(())));
    phone(&r)
        .send_message("to agy", &session(Control::Job(AGY_ROW.into())))
        .unwrap();
    let rows = r.ops.store().list(Some(AGY_ROW)).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].text, "to agy");
    assert_eq!(rows[0].via, Via::Phone);
}

#[test]
fn phone_message_to_a_view_only_row_is_refused_and_queues_nothing() {
    let r = rig();
    let err = phone(&r)
        .send_message("to the agent", &session(Control::ViewOnly))
        .unwrap_err();
    assert_eq!(err.message, "This session is view only.");
    assert!(r.ops.store().list(None).unwrap().is_empty());
}

#[test]
fn phone_message_to_held_agy_session_fails_with_its_message() {
    let r = rig();
    let held = "Another agy has this conversation open.";
    r.ops.set_agy_check(Arc::new(move |_| {
        Err(ApiError::new(ErrorCode::Failed, held))
    }));
    let err = phone(&r)
        .send_message("to agy", &session(Control::Job(AGY_ROW.into())))
        .unwrap_err();
    assert_eq!(err.message, held);
    assert!(r.ops.store().list(None).unwrap().is_empty());
}

struct FakeDir {
    targets: Vec<crate::session_asks::Target>,
    listed: std::collections::HashMap<
        String,
        Result<
            Vec<notchling_engine::contract::commands::Command>,
            notchling_engine::contract::commands::NotLoaded,
        >,
    >,
}

impl crate::session_asks::Directory for FakeDir {
    fn find(&self, id: &str) -> Option<crate::session_asks::Target> {
        self.targets.iter().find(|t| t.id == id).cloned()
    }
    fn runs(&self, _: &crate::session_asks::Target) -> bool {
        true
    }
    fn organization(&self, _: &str) -> String {
        "org".into()
    }
    fn trusted(&self, _: &str, _: &str) -> bool {
        true
    }
    fn real_folder(&self, folder: &str) -> Option<String> {
        Some(folder.to_string())
    }
    fn endpoint(&self, _: &str) -> Option<crate::agent_launch::Listed> {
        None
    }
    fn commands(
        &self,
        target: &crate::session_asks::Target,
        _: Option<&Value>,
    ) -> Option<
        Result<
            Vec<notchling_engine::contract::commands::Command>,
            notchling_engine::contract::commands::NotLoaded,
        >,
    > {
        self.listed.get(&target.id).cloned()
    }
}

#[test]
fn commands_from_asks_maps_every_tool_routes_and_reasons() {
    use notchling_engine::contract::commands::{Command, NotLoaded, Source};
    use notchling_engine::sessions::testutil::TempDir;

    let dir = TempDir::new("bridge-commands-asks");
    let room = Arc::new(crate::acting_ops_tests::FakeRoom::default());
    let inbox = crate::inbox_ops::InboxOps::new(dir.path("inbox"), room.clone());
    let consent = crate::consent_ops::ConsentOps::new(
        Arc::new(notchling_engine::consent::ConsentStore::in_memory_for_tests()),
        room,
        Some(inbox),
        None,
    );
    let target = |id: &str, tool: &'static str| crate::session_asks::Target {
        tool,
        id: id.into(),
        folder: "demo-folder".into(),
        name: "demo".into(),
        remote: false,
        state: crate::session_asks::TargetState::Running,
        also: Vec::new(),
    };
    let mut listed = std::collections::HashMap::new();
    listed.insert(
        "s-claude".into(),
        Ok(vec![Command {
            name: "model".into(),
            description: "Pick model".into(),
            argument_hint: Some("[name]".into()),
            source: Source::BuiltIn,
            available: true,
        }]),
    );
    listed.insert(
        "s-codex".into(),
        Ok(vec![Command {
            name: "review".into(),
            description: "Review".into(),
            argument_hint: None,
            source: Source::BuiltIn,
            available: true,
        }]),
    );
    listed.insert("s-agy".into(), Err(NotLoaded::NotOpen));
    listed.insert(
        "s-agent".into(),
        Ok(vec![Command {
            name: "compact".into(),
            description: "Summarize".into(),
            argument_hint: Some("[focus]".into()),
            source: Source::BuiltIn,
            available: false,
        }]),
    );
    let asks = crate::session_asks::SessionAsks::new(
        consent,
        Arc::new(FakeDir {
            targets: vec![
                target("s-claude", "claude"),
                target("s-codex", "codex"),
                target("s-agy", "antigravity"),
                target("s-agent", "notchling"),
            ],
            listed,
        }),
        Arc::new(|_, _| Err(ApiError::bad_request("unused"))),
        Arc::new(crate::session_children::Children::open(
            dir.path("children.json"),
        )),
        Arc::new(|| true),
    );

    let claude = commands_from_asks(&asks, "s-claude");
    assert_eq!(claude.complete, Some(false));
    assert_eq!(claude.reason, None);
    assert_eq!(claude.commands[0].route.as_deref(), Some("terminal"));
    assert_eq!(
        claude.commands[0].route_with_value.as_deref(),
        Some("message")
    );
    assert_eq!(claude.commands[0].source.as_deref(), Some("built_in"));
    assert_eq!(claude.commands[0].available, Some(true));

    let codex = commands_from_asks(&asks, "s-codex");
    assert_eq!(codex.complete, Some(true));
    assert_eq!(codex.commands[0].route.as_deref(), Some("terminal"));

    let agy = commands_from_asks(&asks, "s-agy");
    assert!(agy.commands.is_empty());
    assert_eq!(agy.reason.as_deref(), Some("not_loaded"));
    assert_eq!(agy.complete, None);

    let agent = commands_from_asks(&asks, "s-agent");
    assert_eq!(agent.complete, Some(true));
    assert_eq!(agent.commands[0].route.as_deref(), Some("compact"));
    assert_eq!(agent.commands[0].available, Some(false));
}

#[test]
fn phone_run_command_to_view_only_is_refused() {
    let r = rig();
    let err = phone(&r)
        .run_command("/compact", &session(Control::ViewOnly))
        .unwrap_err();
    assert_eq!(err.message, "This session is view only.");
}

#[test]
fn phone_run_command_when_acting_off_is_refused() {
    let r = rig();
    r.acting
        .call(
            &bridge_caller(),
            ops::SETTINGS_SET_ACTING,
            &json!({"on": false}),
        )
        .unwrap();
    let err = phone(&r)
        .run_command("/compact", &session(Control::Job(IDLE.into())))
        .unwrap_err();
    assert_eq!(err.message, ACTING_OFF);
}
