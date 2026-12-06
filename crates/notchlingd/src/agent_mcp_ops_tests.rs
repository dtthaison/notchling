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

const TOKEN: &str = "ghp_0123456789abcdefghijkl";

fn leaks(err: &ApiError) -> bool {
    let text = format!("{err:?}");
    text.contains(SECRET) || text.contains(TOKEN)
}

fn secret_bodies() -> Vec<Value> {
    let stdio = |env: Value| json!({"name": "docs", "server": {"command": "npx", "env": env}});
    let http = |headers: Value| {
        json!({"name": "web", "server": {"type": "http", "url": "https://example.com/mcp",
            "headers": headers}})
    };
    vec![
        stdio(json!({"MY_VAR": SECRET})),
        stdio(json!({"DOCS_TOKEN": format!("${{vault:docs-token}} {SECRET}")})),
        stdio(json!({"MY_VAR": format!("{SECRET} ${{vault:docs-token}}")})),
        stdio(json!({"MY_VAR": format!("${{vault:docs-token {SECRET}")})),
        http(json!({"X-Custom": format!("Bearer {TOKEN}")})),
        http(json!({"Authorization": format!("Bearer ${{vault:web}} {TOKEN}")})),
    ]
}

#[test]
fn a_plain_secret_under_any_key_or_beside_a_reference_is_refused_and_never_echoed() {
    let r = rig("plain-anywhere");
    for body in secret_bodies() {
        let mut asked = body.clone();
        asked["action"] = json!("set");
        let err = r
            .call(&app_caller(), ops::AGENT_MCP_SET, body.clone())
            .unwrap_err();
        assert!(!leaks(&err), "{err:?}");
        let err = r
            .call(&agent_caller(), ops::AGENT_MCP_REQUEST, asked.clone())
            .unwrap_err();
        assert!(!leaks(&err), "{err:?}");
        asked["dryRun"] = json!(true);
        let err = r
            .call(&agent_caller(), ops::AGENT_MCP_REQUEST, asked)
            .unwrap_err();
        assert!(!leaks(&err), "{err:?}");
        let refused = server_of(&body).unwrap_err();
        assert!(refused.data.is_some() || !refused.message.is_empty());
    }
    assert!(r.names().is_empty());
    let file = std::fs::read_to_string(config::config_path(&r.mcp.home)).unwrap_or_default();
    assert!(!file.contains(SECRET) && !file.contains(TOKEN));
}

#[test]
fn a_plain_secret_is_refused_with_the_secret_reason() {
    for body in secret_bodies()
        .into_iter()
        .take(3)
        .chain(secret_bodies().into_iter().skip(4))
    {
        let err = server_of(&body).unwrap_err();
        assert_eq!(err.data.as_ref().unwrap()["reason"], "secret", "{body}");
    }
}

#[test]
fn plain_words_beside_references_and_plain_settings_are_accepted() {
    let body = json!({"name": "web", "server": {"type": "http", "url": "https://example.com/mcp",
        "headers": {"Authorization": "Bearer ${vault:web}", "Accept": "application/json"}}});
    server_of(&body).unwrap();
    let body = json!({"name": "docs", "server": {"command": "npx",
        "env": {"NODE_ENV": "production", "PATH": "/usr/local/bin:/usr/bin",
        "DOCS_TOKEN": "${vault:docs-token:password}"}}});
    server_of(&body).unwrap();
}

#[test]
fn a_dry_run_opens_no_card_and_shows_only_references() {
    let r = rig("dry");
    let mut body = stdio("docs");
    body["action"] = json!("set");
    body["dryRun"] = json!(true);
    let reply = r
        .call(&agent_caller(), ops::AGENT_MCP_REQUEST, body)
        .unwrap();
    assert_eq!(reply["dryRun"], true);
    assert_eq!(reply["would"], "ask");
    let shown = reply.to_string();
    assert!(shown.contains("${vault:docs-token}"), "{shown}");
    assert!(!shown.contains(SECRET) && !shown.contains(TOKEN));
    assert!(r.names().is_empty());
}

#[test]
fn a_key_replays_the_same_request_and_refuses_a_different_one() {
    let r = rig("key");
    let with_key = |name: &str| {
        let mut body = stdio(name);
        body["action"] = json!("set");
        body["consent"] = json!({"key": "k1"});
        body
    };
    let first = r
        .call(&agent_caller(), ops::AGENT_MCP_REQUEST, with_key("docs"))
        .unwrap();
    let again = r
        .call(&agent_caller(), ops::AGENT_MCP_REQUEST, with_key("docs"))
        .unwrap();
    assert_eq!(first["request"]["id"], again["request"]["id"]);
    let err = r
        .call(&agent_caller(), ops::AGENT_MCP_REQUEST, with_key("other"))
        .unwrap_err();
    assert_eq!(err.data.as_ref().unwrap()["reason"], "key_reused");
}

#[test]
fn an_http_server_is_saved_through_a_card_with_its_header_references() {
    let r = rig("http");
    let body = json!({"action": "set", "name": "web", "server": {"type": "http",
        "url": "https://example.com/mcp", "headers": {"Authorization": "Bearer ${vault:web}"}}});
    let id = r.card(body);
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.facts[0]["args"]["kind"], "http");
    assert_eq!(row.facts[0]["args"]["secrets"], "web");
    r.apply(&id).unwrap();
    let list = r
        .call(&app_caller(), ops::AGENT_MCP_LIST, json!({}))
        .unwrap();
    assert_eq!(list["servers"][0]["kind"], "http");
    assert_eq!(list["servers"][0]["secrets"], json!(["web"]));
}

#[test]
fn an_agent_cannot_apply_a_card_or_set_through_the_cited_path() {
    let r = rig("agent-apply");
    let mut body = stdio("docs");
    body["action"] = json!("set");
    let id = r.card(body);
    let row = r.consent.get_row(&id).unwrap();
    let mut args = row.change["apply"]["args"].clone();
    args["consentId"] = json!(id);
    for op in [ops::AGENT_MCP_SET, ops::AGENT_MCP_REMOVE] {
        let me = r.mcp.clone();
        let err = Cited::apply(&*r.mcp, &agent_caller(), op, &args, &move |given| {
            me.call(&app_caller(), op, given)
        })
        .unwrap_err();
        assert_eq!(err.data.as_ref().unwrap()["reason"], "app_only");
    }
    assert!(r.names().is_empty());
}

#[test]
fn a_set_card_no_longer_fits_when_the_server_appeared_or_changed() {
    let r = rig("recheck");
    let mut body = stdio("docs");
    body["action"] = json!("set");
    let id = r.card(body);
    let row = r.consent.get_row(&id).unwrap();
    let handler = Apply(Arc::downgrade(&r.mcp));
    assert!(handler.recheck(&row).is_ok());
    r.call(&app_caller(), ops::AGENT_MCP_SET, stdio("docs"))
        .unwrap();
    let why = handler.recheck(&row).unwrap_err();
    assert!(why.contains("docs"), "{why}");
    let err = r.apply(&id).unwrap_err();
    assert_eq!(err.data.as_ref().unwrap()["reason"], "stale");
}

#[test]
fn a_removal_card_no_longer_fits_when_the_server_is_gone() {
    let r = rig("recheck-remove");
    r.call(&app_caller(), ops::AGENT_MCP_SET, stdio("docs"))
        .unwrap();
    let id = r.card(json!({"action": "remove", "name": "docs"}));
    let row = r.consent.get_row(&id).unwrap();
    r.call(
        &app_caller(),
        ops::AGENT_MCP_REMOVE,
        json!({"name": "docs"}),
    )
    .unwrap();
    let handler = Apply(Arc::downgrade(&r.mcp));
    assert!(handler.recheck(&row).unwrap_err().contains("gone"));
}
