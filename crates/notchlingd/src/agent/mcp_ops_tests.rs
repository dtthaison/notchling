use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::agent_mcp_cli::{request_body, scan, split_command};
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::contract::{self, Failure};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use notchling_agent::mcp::{commands, import};
use notchling_events::MemorySink;

const SECRET: &str = "sk-live-0123456789abcdef0123";

struct Rig {
    consent: Arc<ConsentOps>,
    mcp: Arc<McpOps>,
    sink: Arc<MemorySink>,
    tmp: TempDir,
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
    let sink = Arc::new(MemorySink::new());
    let cards = consent(room, inbox, sink.clone());
    let mcp = McpOps::new(cards.clone(), home);
    Rig {
        consent: cards,
        mcp,
        sink,
        tmp,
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
        stdio(json!({"MY_VAR": format!("${{vault:a:{SECRET}}}")})),
        stdio(json!({"MY_VAR": format!("${{vault:Bearer {SECRET}}}")})),
        stdio(json!({"MY_VAR": format!("${{vault:{SECRET}}}")})),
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
    for body in secret_bodies() {
        let err = server_of(&body).unwrap_err();
        assert_eq!(err.data.as_ref().unwrap()["reason"], "secret", "{body}");
        assert!(!leaks(&err), "{err:?}");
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
fn a_dry_run_opens_no_card_saves_nothing_and_shows_the_change_it_would_ask_for() {
    let r = rig("dry");
    let mut body = stdio("docs");
    body["action"] = json!("set");
    body["dryRun"] = json!(true);
    let reply = r
        .call(&agent_caller(), ops::AGENT_MCP_REQUEST, body)
        .unwrap();
    assert_eq!(reply["dryRun"], true);
    assert_eq!(reply["would"], "ask");
    assert_eq!(reply["op"], ops::AGENT_MCP_REQUEST);
    assert_eq!(reply["change"]["action"], "set");
    assert_eq!(reply["change"]["apply"]["op"], ops::AGENT_MCP_SET);
    assert_eq!(
        reply["change"]["apply"]["args"]["server"]["env"]["DOCS_TOKEN"],
        "${vault:docs-token}"
    );
    assert!(r.consent.store().all().unwrap().is_empty());
    assert!(r.names().is_empty());
    assert!(!config::config_path(&r.mcp.home).exists());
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
fn a_card_shows_the_command_a_server_runs_for_its_headers() {
    let r = rig("helper");
    let body = json!({"action": "set", "name": "web", "server": {"type": "http",
        "url": "https://example.com/mcp", "headersHelper": "cd /srv\n./token.sh"}});
    let id = r.card(body);
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.facts[1]["line"], "consent-endpoint-mcp-helper");
    assert_eq!(
        row.facts[1]["args"]["command"],
        "cd /srv \u{21b5} ./token.sh"
    );
    r.apply(&id).unwrap();
    let list = r
        .call(&app_caller(), ops::AGENT_MCP_LIST, json!({}))
        .unwrap();
    assert_eq!(list["servers"][0]["headersHelper"], "cd /srv\n./token.sh");
    assert_eq!(list["servers"][0]["approved"], true);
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

const CANARY: &str = "sk-live-CANARY0123456789abcdef";
const QUIET: &str = "Zq7quietCanaryWord";

fn quiet(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    !["canary0123", "ry0123456789", "quietcanary", "zq7quiet"]
        .iter()
        .any(|part| lower.contains(part))
}

fn canary_bodies() -> Vec<Value> {
    let (head, tail) = CANARY.split_at(12);
    let site = "https://example.com/mcp";
    let env = |env: Value| json!({"name": "docs", "server": {"command": "npx", "env": env}});
    let args = |args: Value| json!({"name": "docs", "server": {"command": "npx", "args": args}});
    let http = |url: String, headers: Value| json!({"name": "web", "server": {"type": "http", "url": url, "headers": headers}});
    vec![
        env(json!({"MY_VAR": CANARY})),
        env(json!({"MY_VAR": format!("${{vault:a}} {CANARY}")})),
        env(json!({"MY_VAR": format!("{CANARY} ${{vault:a}}")})),
        env(json!({"MY_VAR": format!("{head}${{vault:a}}{tail}")})),
        env(json!({"MY_VAR": format!("${{vault:{CANARY}}}")})),
        env(json!({"MY_VAR": format!("${{vault:a {QUIET}")})),
        env(json!({"MY_VAR": format!("${{vault:a:{QUIET}}}")})),
        env(json!({"MY_VAR": format!("${{vault:Bearer {QUIET}}}")})),
        env(json!({"DOCS_TOKEN": QUIET})),
        env(json!({CANARY: "x"})),
        args(json!(["--token", QUIET])),
        args(json!([format!("--token={QUIET}")])),
        args(json!([CANARY])),
        args(json!([format!("${{vault:a {QUIET}")])),
        args(json!([format!("-token={QUIET}")])),
        args(json!(["--header", format!("X-Custom: Bearer {QUIET}")])),
        args(json!([format!("--header=X-Custom: Bearer {QUIET}")])),
        json!({"name": "docs", "server": {"command": CANARY}}),
        json!({"name": "docs", "server": {"command": "npx", "allowTools": [CANARY]}}),
        json!({"name": "docs", "server": {"type": CANARY, "command": "npx"}}),
        http(format!("{site}?api_key={QUIET}"), json!({})),
        http(format!("https://me:{QUIET}@example.com/mcp"), json!({})),
        http(format!("{site}/{CANARY}"), json!({})),
        http(format!("{site}#access_token={QUIET}"), json!({})),
        http(site.into(), json!({"X-Custom": format!("Bearer {QUIET}")})),
        http(
            site.into(),
            json!({"Authorization": format!("Bearer ${{vault:web}} {CANARY}")}),
        ),
        http(site.into(), json!({CANARY: "x"})),
        json!({"name": CANARY, "server": {"command": "npx"}}),
    ]
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn daemon_cli_forms() -> Vec<Vec<String>> {
    let site = "https://example.com/mcp";
    vec![
        strings(&["docs", "--env", &format!("MY_VAR={CANARY}"), "--", "npx"]),
        strings(&["docs", "--env", &format!("DOCS_TOKEN={QUIET}"), "--", "npx"]),
        strings(&[
            "docs",
            "--env",
            &format!("MY_VAR=${{vault:a {QUIET}"),
            "--",
            "npx",
        ]),
        strings(&["docs", "--env", &format!("{CANARY}=x"), "--", "npx"]),
        strings(&["docs", "--", "npx", "--token", QUIET]),
        strings(&["docs", "--", "npx", &format!("-token={QUIET}")]),
        strings(&[
            "docs",
            "--",
            "npx",
            "--header",
            &format!("X-Custom: Bearer {QUIET}"),
        ]),
        strings(&["docs", "--", CANARY]),
        strings(&["docs", "--url", &format!("{site}?api_key={QUIET}")]),
        strings(&["docs", "--url", &format!("{site}#access_token={QUIET}")]),
        strings(&[
            "docs",
            "--url",
            site,
            "--header",
            &format!("X-Custom=Bearer {QUIET}"),
        ]),
        strings(&[CANARY, "--", "npx"]),
        strings(&["docs", &format!("--env={QUIET}"), "--", "npx"]),
        strings(&["docs", &format!("--nope={QUIET}"), "--", "npx"]),
        strings(&["docs", &format!("--{CANARY}"), "--", "npx"]),
        strings(&["docs", "--env", QUIET, "--", "npx"]),
    ]
}

fn local_cli_forms() -> Vec<Vec<String>> {
    let site = "https://example.com/mcp";
    let add = |list: &[&str]| strings(&[&["add"], list].concat());
    vec![
        add(&["docs", "--env", &format!("MY_VAR={CANARY}"), "--", "npx"]),
        add(&["docs", "--env", &format!("DOCS_TOKEN={QUIET}"), "--", "npx"]),
        add(&[
            "docs",
            "--env",
            &format!("MY_VAR=${{vault:a {QUIET}"),
            "--",
            "npx",
        ]),
        add(&[
            "docs",
            "--env",
            &format!("MY_VAR=${{vault:a:{QUIET}}}"),
            "--",
            "npx",
        ]),
        add(&["docs", "--", "npx", "--token", QUIET]),
        add(&["docs", "--", "npx", &format!("--token={QUIET}")]),
        add(&["docs", "--", CANARY]),
        add(&["docs", "--", "npx", &format!("-token={QUIET}")]),
        add(&[
            "docs",
            "--",
            "npx",
            "--header",
            &format!("X-Custom: Bearer {QUIET}"),
        ]),
        add(&["docs", "--url", &format!("{site}#access_token={QUIET}")]),
        add(&["docs", "--url", &format!("{site}?api_key={QUIET}")]),
        add(&[
            "docs",
            "--url",
            &format!("https://me:{QUIET}@example.com/mcp"),
        ]),
        add(&[
            "docs",
            "--url",
            site,
            "--header",
            &format!("X-Custom=Bearer {QUIET}"),
        ]),
        add(&[
            "docs",
            "--url",
            site,
            "--header",
            &format!("Authorization=Bearer ${{vault:web}} {CANARY}"),
        ]),
        add(&[CANARY, "--", "npx"]),
        add(&["docs", &format!("--env=K={QUIET}"), "--", "npx"]),
        strings(&["remove", CANARY]),
        add(&["docs", &format!("--{CANARY}"), "--", "npx"]),
    ]
}

fn claude_with_canaries() -> String {
    let (head, tail) = CANARY.split_at(12);
    json!({"mcpServers": {
        "envtok": {"command": "npx", "env": {"DOCS_TOKEN": CANARY, "MY_VAR": QUIET}},
        "hdr": {"type": "http", "url": "https://example.com/mcp",
            "headers": {"Authorization": format!("Bearer {CANARY}")}},
        "argtok": {"command": "npx", "args": ["--token", QUIET]},
        "split": {"command": "npx", "args": [format!("{head}${{vault:a}}{tail}")]},
        "urlkey": {"type": "http", "url": format!("https://example.com/mcp?api_key={QUIET}")},
        "cmd": {"command": CANARY},
        CANARY: {"command": "npx"},
        "keyed": {"command": "npx", "env": {CANARY: "x"}},
    }})
    .to_string()
}

fn refused_quietly(r: &Rig, caller: &Caller, op: &str, body: Value) {
    let err = r.call(caller, op, body.clone()).unwrap_err();
    assert_eq!(
        err.data.as_ref().map(|d| d["reason"].clone()),
        Some(json!("secret")),
        "{op} {body} {err:?}"
    );
    assert!(quiet(&format!("{err:?}")), "{err:?}");
    shown_quietly(Failure::from_api(Some(op), err), "secret");
}

fn shown_quietly(failure: Failure, reason: &str) {
    assert_eq!(failure.reason, reason);
    for json in [true, false] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            failure.emit(json, &mut out, &mut err),
            contract::BAD_REQUEST
        );
        let shown = format!(
            "{}{}",
            String::from_utf8_lossy(&out),
            String::from_utf8_lossy(&err)
        );
        assert!(quiet(&shown), "{shown}");
    }
}

fn every_file(dir: &std::path::Path, list: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            every_file(&path, list);
        } else {
            list.push(path);
        }
    }
}

#[test]
fn a_canary_secret_reaches_no_reply_output_file_card_or_event_through_any_entry_point() {
    let r = rig("canary");
    for body in canary_bodies() {
        refused_quietly(&r, &app_caller(), ops::AGENT_MCP_SET, body.clone());
        let mut asked = body;
        asked["action"] = json!("set");
        refused_quietly(&r, &agent_caller(), ops::AGENT_MCP_REQUEST, asked.clone());
        asked["dryRun"] = json!(true);
        refused_quietly(&r, &agent_caller(), ops::AGENT_MCP_REQUEST, asked);
    }
    for name in [CANARY.to_string(), format!("{QUIET}${{vault:b}}")] {
        refused_quietly(
            &r,
            &app_caller(),
            ops::AGENT_MCP_REMOVE,
            json!({"name": name}),
        );
        refused_quietly(
            &r,
            &agent_caller(),
            ops::AGENT_MCP_REQUEST,
            json!({"action": "remove", "name": name}),
        );
    }
    let own: &[&str] = &["--url", "--env", "--header"];
    for raw in daemon_cli_forms() {
        let (head, command) = split_command(&raw);
        let body = scan(head, own, &["--replace", "--allow-http"])
            .and_then(|scanned| request_body("set", &scanned, &command));
        match body {
            Ok(body) => {
                refused_quietly(&r, &agent_caller(), ops::AGENT_MCP_REQUEST, body.clone());
                let mut dry = body;
                dry["dryRun"] = json!(true);
                refused_quietly(&r, &agent_caller(), ops::AGENT_MCP_REQUEST, dry);
            }
            Err(message) => {
                assert!(quiet(&message), "{message}");
                shown_quietly(Failure::usage(message), "usage");
            }
        }
    }
    let local = r.tmp.path("local");
    let user = r.tmp.path("user");
    let folder = r.tmp.path("folder");
    for dir in [&local, &user, &folder] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let cx = commands::Context {
        home: &local,
        user_home: Some(user.clone()),
        folder,
    };
    for args in local_cli_forms() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = commands::run(&args, &cx, &mut out, &mut err);
        assert_eq!(code, notchling_agent::cli::BAD_REQUEST, "{args:?}");
        let shown = format!(
            "{}{}",
            String::from_utf8_lossy(&out),
            String::from_utf8_lossy(&err)
        );
        assert!(quiet(&shown), "{shown}");
    }
    let (head, tail) = CANARY.split_at(12);
    let hand = json!({"mcpServers": {
        CANARY: {"command": "npx"},
        "split": {"command": "npx", "args": [format!("{head}${{vault:a}}{tail}")]},
        "frag": {"type": "http", "url": format!("https://example.com/mcp#access_token={QUIET}")},
    }})
    .to_string();
    std::fs::write(cx.folder.join(".mcp.json"), &hand).unwrap();
    std::fs::write(config::config_path(&local), &hand).unwrap();
    for args in [
        strings(&["list"]),
        strings(&["list", "--json"]),
        strings(&["remove", CANARY]),
        strings(&["remove", "split", "--json"]),
        strings(&["remove", "frag"]),
    ] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = commands::run(&args, &cx, &mut out, &mut err);
        assert_eq!(code, notchling_agent::cli::OK, "{args:?}");
        let shown = format!(
            "{}{}",
            String::from_utf8_lossy(&out),
            String::from_utf8_lossy(&err)
        );
        assert!(quiet(&shown), "{shown}");
    }
    std::fs::remove_file(cx.folder.join(".mcp.json")).unwrap();
    std::fs::write(user.join(".claude.json"), claude_with_canaries()).unwrap();
    for json in [false, true] {
        let mut args = strings(&["import", "--from", "claude"]);
        if json {
            args.push("--json".into());
        }
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = commands::run(&args, &cx, &mut out, &mut err);
        assert_eq!(code, notchling_agent::cli::OK);
        let shown = format!(
            "{}{}",
            String::from_utf8_lossy(&out),
            String::from_utf8_lossy(&err)
        );
        assert!(quiet(&shown), "{shown}");
    }
    let found = import::read(import::Source::Claude, &user, None);
    assert!(quiet(&found.warnings.join("\n")), "{:?}", found.warnings);
    let mut saved = Vec::new();
    for item in &found.found {
        let body = json!({"name": item.server.name, "server": item.server.to_json()});
        if gate::server_passes(&item.server) {
            r.call(&app_caller(), ops::AGENT_MCP_SET, body).unwrap();
            saved.push(item.server.name.clone());
        } else {
            refused_quietly(&r, &app_caller(), ops::AGENT_MCP_SET, body);
        }
    }
    assert_eq!(saved, ["envtok", "hdr"]);
    assert_eq!(found.found.len(), 7);
    let list = r
        .call(&app_caller(), ops::AGENT_MCP_LIST, json!({}))
        .unwrap();
    assert!(quiet(&list.to_string()), "{list}");
    let mut files = Vec::new();
    every_file(r.tmp.root(), &mut files);
    assert!(files.iter().any(|f| f.ends_with("config.json")));
    for path in files.iter().filter(|f| !f.ends_with(".claude.json")) {
        let text = String::from_utf8_lossy(&std::fs::read(path).unwrap()).to_string();
        assert!(quiet(&text), "{}", path.display());
    }
    assert!(quiet(&format!("{:?}", r.sink.events())));
    let cards = r.consent.store().all().unwrap();
    assert!(cards.is_empty(), "{cards:?}");
    std::fs::write(config::config_path(&r.mcp.home), &hand).unwrap();
    let list = r
        .call(&app_caller(), ops::AGENT_MCP_LIST, json!({}))
        .unwrap();
    assert_eq!(list["servers"].as_array().map(Vec::len), Some(3));
    assert!(quiet(&list.to_string()), "{list}");
}
