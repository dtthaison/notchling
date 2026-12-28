use super::super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::agent_launch::Listed;
use crate::consent_testkit::{agent_caller, verified};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use notchling_engine::consent::ConsentStore;
use notchling_engine::contract::commands::{Command, Ground, NotLoaded};
use notchling_engine::contract::{Tool, ToolCommands};
use std::sync::Mutex;

struct Dir;

impl Directory for Dir {
    fn find(&self, id: &str) -> Option<Target> {
        Some(Target {
            id: id.to_string(),
            tool: Tool::of_session(id).map_or("claude", Tool::name),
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
        (!folder.ends_with("missing")).then(|| folder.to_string())
    }
    fn endpoint(&self, _name: &str) -> Option<Listed> {
        None
    }
    fn commands(
        &self,
        target: &Target,
        state: Option<&Value>,
    ) -> Option<Result<Vec<Command>, NotLoaded>> {
        if target.id.ends_with("away") {
            return None;
        }
        let ground = Ground {
            state,
            ..Ground::at(std::path::Path::new("nonexistent-home-719"), "")
        };
        Some(Tool::parse(target.tool)?.commands(&ground))
    }
    fn commands_in(
        &self,
        tool: Tool,
        folder: &str,
        config_dir: Option<&str>,
    ) -> Option<Result<Vec<Command>, NotLoaded>> {
        let ground = Ground {
            claude_dir: config_dir.map(std::path::Path::new),
            ..Ground::at(std::path::Path::new("nonexistent-home-719"), folder)
        };
        Some(tool.commands(&ground))
    }
    fn account_dir(&self, account: &str) -> Option<Option<String>> {
        match account {
            "main" => Some(None),
            "lane" => Some(Some("nonexistent-lane-719".to_string())),
            _ => None,
        }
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

fn state_of(op: &str, args: &Value, compacts: bool) -> Value {
    match op {
        ops::AGY_STATE if args["id"] == json!("agy:app") => {
            json!({"open": true, "app": true, "commands": []})
        }
        ops::AGY_STATE if args["id"] != json!("agy:closed") => json!({
            "open": true,
            "commands": [{"name": "goal", "description": "Run until done.", "argumentHint": null}],
        }),
        ops::AGY_STATE => json!({"open": false, "commands": []}),
        ops::AGENT_STATE => json!({"open": true, "compact": compacts}),
        _ => json!({"ok": true}),
    }
}

fn me() -> AgentIdentity {
    let mut me = verified("parent");
    me.organization = Some("Personal".to_string());
    me
}

fn rig(tag: &str, compacts: bool) -> Rig {
    rig_as(tag, compacts, me())
}

fn rig_as(tag: &str, compacts: bool, me: AgentIdentity) -> Rig {
    let tmp = TempDir::new(tag);
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = ConsentOps::with_clock(
        Arc::new(ConsentStore::in_memory_for_tests()),
        room,
        Some(inbox),
        None,
        Arc::new(now_ms),
    );
    let who = Arc::new(Mutex::new(me));
    consent.bind_identity(Arc::new(move |_| who.lock().unwrap().clone()));
    consent.start();
    let calls: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
    let log = calls.clone();
    let run: Runner = Arc::new(move |op: &str, args: &Value| {
        log.lock().unwrap().push((op.to_string(), args.clone()));
        Ok(state_of(op, args, compacts))
    });
    let asks = SessionAsks::with_clock(
        consent.clone(),
        Arc::new(Dir),
        run,
        Arc::new(Children::in_memory()),
        Arc::new(|| true),
        Arc::new(|| 1_000),
    );
    Rig {
        _tmp: tmp,
        consent,
        asks,
        calls,
    }
}

impl Rig {
    fn call(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.asks.call(&agent_caller(), op, &args)
    }

    fn list(&self, id: &str) -> Vec<Value> {
        let reply = self
            .call(ops::SESSION_COMMANDS, json!({"id": id}))
            .unwrap_or_else(|e| panic!("{id}: {}", e.message));
        reply["commands"].as_array().unwrap().clone()
    }

    fn run_line(&self, id: &str, line: &str) -> Result<Value, ApiError> {
        self.call(ops::SESSION_RUN, json!({"id": id, "command": line}))
    }

    fn acted(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(op, _)| op.clone())
            .filter(|op| op != ops::AGY_STATE && op != ops::AGENT_STATE)
            .collect()
    }

    fn change(&self, reply: &Value) -> Value {
        let id = reply["request"]["id"].as_str().expect("a card");
        self.consent.store().get(id).unwrap().unwrap().change
    }
}

fn reason(error: &ApiError) -> String {
    error.data.as_ref().map_or_else(String::new, |data| {
        data["reason"].as_str().unwrap_or_default().to_string()
    })
}

fn row<'a>(rows: &'a [Value], name: &str) -> &'a Value {
    rows.iter()
        .find(|r| r["name"] == json!(name))
        .unwrap_or_else(|| panic!("no {name}"))
}

#[test]
fn the_list_is_a_read_an_agent_may_make() {
    let r = rig("commands-tier", false);
    assert_eq!(r.asks.spec(ops::SESSION_COMMANDS), Some(OpSpec::AGENT_READ));
}

#[test]
fn every_tool_lists_its_commands_with_where_each_one_goes() {
    let r = rig("commands-list", false);
    let claude = r.list("0a1b2c3d");
    assert_eq!(row(&claude, "compact")["route"], "message");
    assert_eq!(row(&claude, "compact")["source"], "built_in");
    assert_eq!(row(&claude, "plugin")["route"], "terminal");

    let bare = row(&claude, "model");
    assert_eq!(bare["route"], "terminal");
    assert_eq!(bare["routeWithValue"], "message");
    assert!(row(&claude, "plugin").get("routeWithValue").is_none());

    let codex = r.list("codex:one");
    assert_eq!(row(&codex, "review")["route"], "terminal");
    assert_eq!(row(&codex, "model")["route"], "app");
    assert_eq!(row(&codex, "model")["action"], "model_picker");

    let agy = r.list("agy:one");
    assert_eq!(row(&agy, "goal")["route"], "message");
    assert_eq!(row(&agy, "goal")["source"], "session");

    let agent = r.list("notchling:one");
    assert_eq!(row(&agent, "mode")["route"], "option");
    assert_eq!(row(&agent, "mode")["option"], "mode");
    assert_eq!(row(&agent, "compact")["route"], "compact");
    assert_eq!(row(&agent, "compact")["available"], false);
    assert!(r.acted().is_empty());
}

#[test]
fn a_list_that_cannot_be_read_says_why() {
    let r = rig("commands-why", false);
    let closed = r
        .call(ops::SESSION_COMMANDS, json!({"id": "agy:closed"}))
        .unwrap_err();
    assert_eq!(reason(&closed), "not_loaded");
    let away = r
        .call(ops::SESSION_COMMANDS, json!({"id": "codex:away"}))
        .unwrap_err();
    assert_eq!(reason(&away), "not_here");
}

#[test]
fn an_unknown_word_is_refused_where_the_list_is_complete() {
    let r = rig("commands-unknown", true);
    for id in ["codex:one", "agy:one", "notchling:one"] {
        let run = r.run_line(id, "/approve c1").unwrap_err();
        assert_eq!(reason(&run), "unknown_command", "{id}");
    }
    for id in ["0a1b2c3d", "codex:one", "agy:one", "notchling:one"] {
        let say = r
            .call(ops::SESSION_SAY, json!({"id": id, "text": "/approve c1"}))
            .unwrap_err();
        assert_eq!(reason(&say), "unknown_command", "{id}");
    }
    assert!(r.acted().is_empty());
}

fn lines(change_card: &Value) -> Vec<String> {
    change_card["request"]["facts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| f["line"].as_str().map(String::from))
        .collect()
}

#[test]
fn an_unknown_word_for_claude_code_goes_to_the_card_and_says_so() {
    let r = rig("commands-claude-unknown", false);
    let reply = r.run_line("0a1b2c3d", "/statusline").expect("a card");
    assert_eq!(r.change(&reply)["message"], "/statusline");
    let unknown = "consent-session-unknown-command".to_string();
    assert!(lines(&reply).contains(&unknown), "{reply}");
    let known = r.run_line("0a1b2c3d", "/context").expect("a card");
    assert!(!lines(&known).contains(&unknown), "{known}");
    let args = json!({"id": "0a1b2c3d", "text": "/statusline", "asCommand": true});
    let said = r.call(ops::SESSION_SAY, args).expect("a card");
    assert!(lines(&said).contains(&unknown), "{said}");
}

#[test]
fn a_space_after_the_slash_does_not_slip_a_command_past_say() {
    let r = rig("commands-space", true);
    let args = json!({"id": "notchling:one", "text": "/ compact"});
    let refused = r.call(ops::SESSION_SAY, args).unwrap_err();
    assert_eq!(reason(&refused), "use_command", "{}", refused.message);
    assert!(refused.message.contains("/compact"), "{}", refused.message);
    let args = json!({"id": "codex:one", "text": "/ review"});
    let refused = r.call(ops::SESSION_SAY, args).unwrap_err();
    assert!(refused.message.contains("/review"), "{}", refused.message);
    assert!(r.acted().is_empty());
}

#[test]
fn an_unverified_caller_is_told_nothing_of_a_session_commands() {
    let mut stranger = me();
    stranger.verified = false;
    let r = rig_as("commands-unverified", false, stranger);
    let reply = r
        .call(ops::SESSION_COMMANDS, json!({"id": "codex:one"}))
        .expect("answered");
    assert_eq!(reply["reason"], "no_session", "{reply}");
    assert_eq!(reply["commands"], json!([]));
}

#[test]
fn another_organization_is_refused_before_the_commands_are_looked_at() {
    let mut other = me();
    other.organization = Some("Workflow".to_string());
    let r = rig_as("commands-other-org", false, other);
    let listed = r
        .call(ops::SESSION_COMMANDS, json!({"id": "codex:one"}))
        .unwrap_err();
    assert_eq!(reason(&listed), "other_organization");
    for text in ["/approve c1", "/review", "/compact"] {
        let args = json!({"id": "codex:one", "text": text});
        let said = r.call(ops::SESSION_SAY, args).unwrap_err();
        assert_eq!(reason(&said), "other_organization", "{text}");
        let run = r.run_line("codex:one", text).unwrap_err();
        assert_eq!(reason(&run), "other_organization", "{text}");
    }
    assert!(r.calls.lock().unwrap().is_empty());
}

#[test]
fn a_session_in_its_own_app_does_not_say_to_open_it() {
    let r = rig("commands-agy-app", false);
    for refused in [
        r.call(ops::SESSION_COMMANDS, json!({"id": "agy:app"})),
        r.run_line("agy:app", "/goal"),
    ] {
        let refused = refused.unwrap_err();
        assert_eq!(reason(&refused), "not_here", "{}", refused.message);
        assert_ne!(refused.message, notchling_locale::chat::slash_not_loaded());
    }
}

#[test]
fn a_codex_command_is_never_sent_as_text() {
    let r = rig("commands-codex-text", false);
    for text in ["/review", "/diff", "/model", "/new"] {
        for as_command in [false, true] {
            let args = json!({"id": "codex:one", "text": text, "asCommand": as_command});
            let refused = r.call(ops::SESSION_SAY, args).unwrap_err();
            assert!(
                ["needs_terminal", "app_action"].contains(&reason(&refused).as_str()),
                "{text}: {}",
                refused.message
            );
        }
    }
    let run = r.run_line("codex:one", "/review").unwrap_err();
    assert_eq!(reason(&run), "needs_terminal");
    assert!(run.message.contains("Codex"), "{}", run.message);
    assert!(r.acted().is_empty());
}

#[test]
fn an_antigravity_command_takes_a_card_and_is_refused_before_the_list_is_known() {
    let r = rig("commands-agy-run", false);
    let reply = r.run_line("agy:one", "/goal ship it").unwrap();
    assert_eq!(r.change(&reply)["message"], "/goal ship it");
    assert_eq!(r.change(&reply)["action"], "run");
    let closed = r.run_line("agy:closed", "/goal").unwrap_err();
    assert_eq!(reason(&closed), "not_loaded");
}

#[test]
fn a_notchling_agent_option_asks_to_set_it_and_compact_needs_the_agent_to_say_so() {
    let r = rig("commands-agent-option", false);
    let reply = r.run_line("notchling:one", "/mode plan").unwrap();
    let change = r.change(&reply);
    assert_eq!(change["action"], "tune");
    assert_eq!(change["option"], "mode");
    assert_eq!(change["value"], "plan");
    let full = r.run_line("notchling:one", "/mode full").unwrap_err();
    assert_eq!(reason(&full), "never");
    let bare = r.run_line("notchling:one", "/effort").unwrap_err();
    assert_eq!(reason(&bare), "needs_value");
    let quiet = r.run_line("notchling:one", "/compact").unwrap_err();
    assert_eq!(reason(&quiet), "not_available");
    let todos = r.run_line("notchling:one", "/todos").unwrap_err();
    assert_eq!(reason(&todos), "needs_terminal");

    let r = rig("commands-agent-compact", true);
    let reply = r.run_line("notchling:one", "/compact").unwrap();
    assert_eq!(r.change(&reply)["action"], "run");
}

#[test]
fn a_command_the_app_does_itself_says_which_action_it_is() {
    let r = rig("commands-app-action", false);
    for (line, action) in [
        ("/model", "model_picker"),
        ("/new", "new_session"),
        ("/delete", "delete_session"),
        ("/quit", "nothing"),
    ] {
        let refused = r.run_line("codex:one", line).unwrap_err();
        assert_eq!(reason(&refused), "app_action", "{line}");
        let data = refused.data.unwrap_or_default();
        assert_eq!(
            (&data["route"], &data["action"]),
            (&json!("app"), &json!(action))
        );
    }
    assert!(r.acted().is_empty());
}

#[test]
fn say_passes_a_message_command_on_and_points_the_others_to_session_command() {
    let r = rig("commands-say-routes", true);
    for line in ["/compact", "/mode plan"] {
        let args = json!({"id": "notchling:one", "text": line});
        let refused = r.call(ops::SESSION_SAY, args).unwrap_err();
        assert_eq!(reason(&refused), "use_command", "{line}");
    }
    for (id, line) in [("0a1b2c3d", "/compact"), ("agy:one", "/goal ship it")] {
        let reply = r
            .call(ops::SESSION_SAY, json!({"id": id, "text": line}))
            .unwrap();
        assert_eq!(r.change(&reply)["message"], line, "{id}");
    }
}

#[test]
fn commands_by_tool_and_folder_list_for_draft_chats() {
    let r = rig("commands-draft", false);
    let codex = r
        .call(
            ops::SESSION_COMMANDS,
            json!({"tool": "codex", "folder": "/work/a"}),
        )
        .unwrap();
    assert_eq!(codex["id"], Value::Null);
    assert_eq!(codex["tool"], "codex");
    let codex_rows = codex["commands"].as_array().unwrap();
    assert_eq!(row(codex_rows, "review")["route"], "terminal");

    let agent = r
        .call(
            ops::SESSION_COMMANDS,
            json!({"tool": "agent", "folder": "/work/a"}),
        )
        .unwrap();
    assert_eq!(agent["id"], Value::Null);
    assert_eq!(agent["tool"], "notchling");
    let agent_rows = agent["commands"].as_array().unwrap();
    assert_eq!(row(agent_rows, "mode")["route"], "option");

    let agy = r
        .call(
            ops::SESSION_COMMANDS,
            json!({"tool": "agy", "folder": "/work/a"}),
        )
        .unwrap_err();
    assert_eq!(reason(&agy), "not_loaded");

    let relative = r
        .call(
            ops::SESSION_COMMANDS,
            json!({"tool": "codex", "folder": "relative/path"}),
        )
        .unwrap_err();
    assert_eq!(relative.code, ErrorCode::BadRequest);

    let unknown = r
        .call(
            ops::SESSION_COMMANDS,
            json!({"tool": "bogus", "folder": "/work/a"}),
        )
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::BadRequest);

    let mut other = me();
    other.organization = Some("Workflow".to_string());
    let r_other = rig_as("commands-draft-other-org", false, other);
    let refused = r_other
        .call(
            ops::SESSION_COMMANDS,
            json!({"tool": "codex", "folder": "/work/a"}),
        )
        .unwrap_err();
    assert_eq!(reason(&refused), "other_organization");

    let mut stranger = me();
    stranger.verified = false;
    let r_stranger = rig_as("commands-draft-unverified", false, stranger);
    let reply = r_stranger
        .call(
            ops::SESSION_COMMANDS,
            json!({"tool": "codex", "folder": "/work/a"}),
        )
        .unwrap();
    assert_eq!(reply["reason"], "no_session");
    assert_eq!(reply["commands"], json!([]));

    let missing = r
        .call(
            ops::SESSION_COMMANDS,
            json!({"tool": "codex", "folder": "/work/missing"}),
        )
        .unwrap_err();
    assert_eq!(reason(&missing), "bad_value");

    let claude = r
        .call(
            ops::SESSION_COMMANDS,
            json!({"tool": "claude", "folder": "/work/a", "account": "lane"}),
        )
        .unwrap();
    assert_eq!(claude["tool"], "claude");
    assert!(!claude["commands"].as_array().unwrap().is_empty());

    let bad_account = r
        .call(
            ops::SESSION_COMMANDS,
            json!({"tool": "claude", "folder": "/work/a", "account": "nope"}),
        )
        .unwrap_err();
    assert_eq!(reason(&bad_account), "bad_value");
}
