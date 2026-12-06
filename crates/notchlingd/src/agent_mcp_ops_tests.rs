use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use notchling_events::MemorySink;

const SECRET: &str = "sk-live-0123456789abcdef0123";

struct Rig {
    consent: Arc<ConsentOps>,
    mcp: Arc<McpOps>,
    _tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str) -> Rig {
    let tmp = TempDir::new(&format!("agent-mcp-{tag}"));
    let home = tmp.path("agent");
    std::fs::create_dir_all(&home).unwrap();
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let cards = consent(room, inbox, Arc::new(MemorySink::new()));
    let mcp = McpOps::new(cards.clone(), home);
    Rig {
        consent: cards,
        mcp,
        _tmp: tmp,
    }
}

fn stdio(name: &str) -> Value {
    json!({"name": name, "server": {"command": "npx", "args": ["-y", "docs-server"],
        "env": {"DOCS_TOKEN": "${vault:docs-token}"}}})
}

impl Rig {
    fn call(&self, caller: &Caller, op: &str, args: Value) -> Result<Value, ApiError> {
        self.mcp.call(caller, op, &args)
    }

    fn card(&self, args: Value) -> String {
        let reply = self
            .call(&agent_caller(), ops::AGENT_MCP_REQUEST, args)
            .unwrap();
        assert_eq!(reply["state"], "waiting", "{reply}");
        reply["request"]["id"].as_str().unwrap().to_string()
    }

    fn apply(&self, id: &str) -> Result<Value, ApiError> {
        let row = self.consent.get_row(id).unwrap();
        let op = row.change["apply"]["op"].as_str().unwrap().to_string();
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        let me = self.mcp.clone();
        let run_op = op.clone();
        Cited::apply(&*self.mcp, &app_caller(), &op, &args, &move |given| {
            me.call(&app_caller(), &run_op, given)
        })
    }

    fn names(&self) -> Vec<String> {
        self.call(&app_caller(), ops::AGENT_MCP_LIST, json!({}))
            .unwrap()["servers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap().to_string())
            .collect()
    }
}

#[test]
fn the_ops_have_the_right_tiers_and_only_a_card_claims_set_and_remove() {
    let r = rig("tiers");
    let spec = |op| r.mcp.spec(op);
    assert_eq!(spec(ops::AGENT_MCP_LIST), Some(OpSpec::AGENT_READ));
    assert_eq!(spec(ops::AGENT_MCP_REQUEST), Some(OpSpec::AGENT_ACTS));
    assert_eq!(spec(ops::AGENT_MCP_SET), Some(OpSpec::APP));
    assert_eq!(spec(ops::AGENT_MCP_REMOVE), Some(OpSpec::APP));
    let cited: &dyn Cited = &*r.mcp;
    assert!(cited.claims(ops::AGENT_MCP_SET, &json!({"consentId": "c1"})));
    assert!(cited.claims(ops::AGENT_MCP_REMOVE, &json!({"consentId": "c1"})));
    assert!(!cited.claims(ops::AGENT_MCP_SET, &json!({"name": "x"})));
    assert!(!cited.claims(ops::AGENT_MCP_REQUEST, &json!({"consentId": "c1"})));
}

#[test]
fn the_app_sets_lists_and_removes_at_once() {
    let r = rig("app");
    let reply = r
        .call(&app_caller(), ops::AGENT_MCP_SET, stdio("docs"))
        .unwrap();
    assert_eq!(reply["saved"], true);
    assert_eq!(reply["created"], true);
    assert_eq!(reply["server"]["kind"], "stdio");
    assert_eq!(reply["server"]["secrets"], json!(["docs-token"]));
    assert_eq!(reply["server"]["approved"], true);
    assert_eq!(r.names(), ["docs"]);
    let gone = r
        .call(
            &app_caller(),
            ops::AGENT_MCP_REMOVE,
            json!({"name": "docs"}),
        )
        .unwrap();
    assert_eq!(gone["removed"], true);
    assert!(r.names().is_empty());
    let again = r
        .call(
            &app_caller(),
            ops::AGENT_MCP_REMOVE,
            json!({"name": "docs"}),
        )
        .unwrap_err();
    assert!(again.message.contains("no MCP server"), "{again:?}");
}

#[test]
fn a_second_set_needs_replace() {
    let r = rig("replace");
    r.call(&app_caller(), ops::AGENT_MCP_SET, stdio("docs"))
        .unwrap();
    let err = r
        .call(&app_caller(), ops::AGENT_MCP_SET, stdio("docs"))
        .unwrap_err();
    assert!(err.message.contains("already exists"), "{err:?}");
    let mut again = stdio("docs");
    again["replace"] = json!(true);
    let reply = r.call(&app_caller(), ops::AGENT_MCP_SET, again).unwrap();
    assert_eq!(reply["created"], false);
}

#[test]
fn a_secret_value_is_refused_and_never_echoed() {
    let r = rig("secret");
    let in_env = json!({"name": "docs", "server": {"command": "npx",
        "env": {"DOCS_TOKEN": SECRET}}});
    let in_args = json!({"name": "docs", "server": {"command": "npx",
        "args": ["--token", SECRET]}});
    let in_url = json!({"name": "docs", "server": {"type": "http",
        "url": format!("https://example.com/mcp?api_key={SECRET}")}});
    for body in [in_env, in_args, in_url] {
        for (caller, op) in [
            (app_caller(), ops::AGENT_MCP_SET),
            (agent_caller(), ops::AGENT_MCP_REQUEST),
        ] {
            let mut body = body.clone();
            body["action"] = json!("set");
            let err = r.call(&caller, op, body).unwrap_err();
            assert!(!format!("{err:?}").contains(SECRET), "{err:?}");
        }
    }
    assert!(r.names().is_empty());
    let file = std::fs::read_to_string(config::config_path(&r.mcp.home)).unwrap_or_default();
    assert!(!file.contains(SECRET));
}

#[test]
fn an_agent_request_opens_a_card_and_changes_nothing_until_the_app_applies_it() {
    let r = rig("card");
    let mut body = stdio("docs");
    body["action"] = json!("set");
    let id = r.card(body);
    assert!(r.names().is_empty());
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, AGENT_MCP);
    assert_eq!(row.change["apply"]["op"], ops::AGENT_MCP_SET);
    assert!(!row.change.to_string().contains(SECRET));
    assert_eq!(row.facts[0]["args"]["secrets"], "docs-token");
    let done = r.apply(&id).unwrap();
    assert_eq!(done["saved"], true);
    assert_eq!(r.names(), ["docs"]);
    let id = r.card(json!({"action": "remove", "name": "docs"}));
    assert_eq!(r.names(), ["docs"]);
    r.apply(&id).unwrap();
    assert!(r.names().is_empty());
}

#[test]
fn a_card_for_something_else_or_a_changed_server_is_refused() {
    let r = rig("stale");
    r.call(&app_caller(), ops::AGENT_MCP_SET, stdio("docs"))
        .unwrap();
    let id = r.card(json!({"action": "remove", "name": "docs"}));
    let other = r.mcp.clone();
    let err = Cited::apply(
        &*r.mcp,
        &app_caller(),
        ops::AGENT_MCP_REMOVE,
        &json!({"consentId": id, "name": "elsewhere"}),
        &move |given| other.call(&app_caller(), ops::AGENT_MCP_REMOVE, given),
    )
    .unwrap_err();
    assert_eq!(err.data.as_ref().unwrap()["reason"], "needs_consent");
    let mut changed = stdio("docs");
    changed["replace"] = json!(true);
    changed["server"]["args"] = json!(["-y", "other-server"]);
    r.call(&app_caller(), ops::AGENT_MCP_SET, changed).unwrap();
    let err = r.apply(&id).unwrap_err();
    assert_eq!(err.data.as_ref().unwrap()["reason"], "stale");
    assert_eq!(r.names(), ["docs"]);
}

#[test]
fn an_agent_request_needs_a_session_and_a_known_action() {
    let r = rig("usage");
    let err = r
        .call(
            &agent_caller(),
            ops::AGENT_MCP_REQUEST,
            json!({"action": "x", "name": "docs"}),
        )
        .unwrap_err();
    assert!(err.message.contains("agent.mcp.request takes"), "{err:?}");
    let err = r
        .call(
            &agent_caller(),
            ops::AGENT_MCP_REQUEST,
            json!({"action": "remove", "name": "docs"}),
        )
        .unwrap_err();
    assert!(err.message.contains("no MCP server"), "{err:?}");
}
