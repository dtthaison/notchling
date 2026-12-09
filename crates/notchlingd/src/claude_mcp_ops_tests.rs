use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use notchling_events::MemorySink;
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex as StdMutex;

const SECRET: &str = "sk-live-0123456789abcdef0123";

const FAKE: &str = r#"#!/bin/sh
here="$(dirname "$0")"
{ printf '%s\n' "$@"; echo "--"; pwd; } >> "$here/calls.log"
case "$1 $2" in
"mcp list")
  echo 'Checking MCP server health...'
  echo ''
  echo 'notion: https://mcp.notion.com/mcp (HTTP) - ! Needs authentication'
  echo 'docs: npx -y docs-server - ✓ Connected'
  exit 0 ;;
"mcp get")
  echo 'notion:'
  echo '  Scope: Local config (private to you in this project)'
  echo '  Status: ! Needs authentication'
  echo '  Type: http'
  echo '  URL: https://mcp.notion.com/mcp'
  exit 0 ;;
"mcp add")
  for a in "$@"; do
    case "$a" in *fail-me*) echo "could not add $a" >&2; exit 1 ;; esac
  done
  exit 0 ;;
"mcp remove") exit 0 ;;
"mcp login")
  if [ ! -t 0 ]; then echo "needs an interactive terminal"; exit 2; fi
  echo 'Visit this URL to authorize:'
  echo '  https://mcp.notion.com/authorize?response_type=code&amp;client_id=abc&amp;state=1'
  sleep 1
  exit 0 ;;
esac
exit 9
"#;

struct Vaults(StdMutex<Vec<String>>);

impl Secrets for Vaults {
    fn exists(&self, entry: &str) -> bool {
        entry != "missing"
    }

    fn value(
        &self,
        _caller: &Caller,
        entry: &str,
        _folder: &str,
        _command: &str,
    ) -> Result<String, ApiError> {
        self.0.lock().unwrap().push(entry.to_string());
        Ok(SECRET.to_string())
    }
}

#[derive(Default)]
struct Opened(StdMutex<Vec<String>>);

impl Opener for Opened {
    fn open(&self, url: &str) {
        self.0.lock().unwrap().push(url.to_string());
    }
}

struct Rig {
    consent: Arc<ConsentOps>,
    mcp: Arc<ClaudeMcp>,
    vault: Arc<Vaults>,
    opened: Arc<Opened>,
    tmp: TempDir,
    project: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str, limit: Duration) -> Rig {
    let tmp = TempDir::new(&format!("claude-mcp-{tag}"));
    let bin = tmp.path("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let script = bin.join("claude");
    std::fs::write(&script, FAKE).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let project = tmp.path("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(tmp.path("home")).unwrap();
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let sink = Arc::new(MemorySink::new());
    let cards = consent(room, inbox, sink);
    let vault = Arc::new(Vaults(StdMutex::new(Vec::new())));
    let opened = Arc::new(Opened::default());
    let mcp = ClaudeMcp::with_limit(
        cards.clone(),
        vault.clone(),
        opened.clone(),
        tmp.path("home"),
        Some(script),
        limit,
    );
    Rig {
        consent: cards,
        mcp,
        vault,
        opened,
        tmp,
        project,
    }
}

impl Rig {
    fn call(&self, caller: &Caller, op: &str, args: Value) -> Result<Value, ApiError> {
        self.mcp.call(caller, op, &args)
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.tmp.path("bin/calls.log")).unwrap_or_default()
    }

    fn project(&self) -> String {
        self.project.display().to_string()
    }

    fn card(&self, args: Value) -> String {
        let reply = self
            .call(&agent_caller(), ops::CLAUDE_MCP_REQUEST, args)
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

    fn login_state(&self, name: &str) -> Value {
        for _ in 0..100 {
            let reply = self
                .call(
                    &app_caller(),
                    ops::CLAUDE_MCP_LIST,
                    json!({"project": self.project()}),
                )
                .unwrap();
            let now = reply["logins"]
                .as_array()
                .unwrap()
                .iter()
                .find(|l| l["name"] == name)
                .cloned()
                .unwrap_or(Value::Null);
            if now["state"] != "waiting" {
                return now;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("sign-in never finished");
    }
}

fn docs(project: &str) -> Value {
    json!({"action": "add", "project": project, "spec": {"name": "docs", "kind": "stdio",
        "command": "npx", "args": ["-y", "docs-server"],
        "env": [{"key": "DOCS_TOKEN", "vault": "docs-token"}]}})
}

#[test]
fn the_ops_have_the_right_tiers_and_only_a_card_claims_the_changes() {
    let r = rig("tiers", Duration::from_secs(30));
    let spec = |op| r.mcp.spec(op);
    assert_eq!(spec(ops::CLAUDE_MCP_LIST), Some(OpSpec::AGENT_READ));
    assert_eq!(spec(ops::CLAUDE_MCP_REQUEST), Some(OpSpec::AGENT_ACTS));
    for op in [
        ops::CLAUDE_MCP_ADD,
        ops::CLAUDE_MCP_REMOVE,
        ops::CLAUDE_MCP_LOGIN,
    ] {
        assert_eq!(spec(op), Some(OpSpec::APP));
        let cited: &dyn Cited = &*r.mcp;
        assert!(cited.claims(op, &json!({"consentId": "c1"})));
        assert!(!cited.claims(op, &json!({"name": "x"})));
    }
}

#[test]
fn a_list_reads_the_servers_and_never_returns_a_target_path_or_secret() {
    let r = rig("list", Duration::from_secs(30));
    let reply = r
        .call(
            &app_caller(),
            ops::CLAUDE_MCP_LIST,
            json!({"project": r.project()}),
        )
        .unwrap();
    let servers = reply["servers"].as_array().unwrap();
    assert_eq!(servers.len(), 2);
    assert_eq!(servers[0]["name"], "notion");
    assert_eq!(servers[0]["state"], "needs_sign_in");
    assert_eq!(servers[0]["summary"], "mcp.notion.com");
    assert_eq!(servers[1]["state"], "connected");
    assert_eq!(servers[1]["summary"], "npx");
    assert!(reply["presets"].as_array().unwrap().len() >= 5);
    assert!(r
        .log()
        .contains(&r.project.file_name().unwrap().to_string_lossy().to_string()));
}

#[test]
fn an_add_resolves_vault_entries_at_run_time_and_never_returns_them() {
    let r = rig("add", Duration::from_secs(30));
    let reply = r
        .call(&app_caller(), ops::CLAUDE_MCP_ADD, docs(&r.project()))
        .unwrap();
    assert_eq!(reply["added"], true);
    assert_eq!(reply["name"], "docs");
    assert!(!reply.to_string().contains(SECRET));
    assert_eq!(*r.vault.0.lock().unwrap(), ["docs-token"]);
    let log = r.log();
    assert!(log.contains("mcp\nadd\n"));
    assert!(log.contains(&format!("DOCS_TOKEN={SECRET}")));
}

#[test]
fn a_failed_add_hides_the_secret_in_its_reason() {
    let r = rig("fail", Duration::from_secs(30));
    let mut body = docs(&r.project());
    body["spec"]["name"] = json!("fail-me");
    let err = r
        .call(&app_caller(), ops::CLAUDE_MCP_ADD, body)
        .unwrap_err();
    assert!(!format!("{err:?}").contains(SECRET), "{err:?}");
}

#[test]
fn a_secret_typed_as_a_value_is_refused_and_never_echoed() {
    let r = rig("typed", Duration::from_secs(30));
    let in_env = json!({"action": "add", "project": r.project(), "spec": {"name": "docs",
        "kind": "stdio", "command": "npx", "env": [{"key": "DOCS_TOKEN", "value": SECRET}]}});
    let in_url = json!({"action": "add", "project": r.project(), "spec": {"name": "web",
        "kind": "http", "url": format!("https://example.com/mcp?api_key={SECRET}")}});
    for body in [in_env, in_url] {
        for (caller, op) in [
            (app_caller(), ops::CLAUDE_MCP_ADD),
            (agent_caller(), ops::CLAUDE_MCP_REQUEST),
        ] {
            let err = r.call(&caller, op, body.clone()).unwrap_err();
            assert!(!format!("{err:?}").contains(SECRET), "{err:?}");
        }
    }
    assert!(r.log().is_empty());
}

#[test]
fn a_scope_that_belongs_to_a_project_needs_a_folder() {
    let r = rig("scope", Duration::from_secs(30));
    let mut body = docs(&r.project());
    body.as_object_mut().unwrap().remove("project");
    let err = r
        .call(&app_caller(), ops::CLAUDE_MCP_ADD, body.clone())
        .unwrap_err();
    assert_eq!(err.data.as_ref().unwrap()["reason"], "no_project");
    body["scope"] = json!("user");
    r.call(&app_caller(), ops::CLAUDE_MCP_ADD, body).unwrap();
    assert!(r.log().contains("--scope\nuser"));
}

#[test]
fn a_preset_adds_its_url_and_a_remove_runs() {
    let r = rig("preset", Duration::from_secs(30));
    let reply = r
        .call(
            &app_caller(),
            ops::CLAUDE_MCP_ADD,
            json!({"preset": "notion", "project": r.project(), "spec": null}),
        )
        .unwrap();
    assert_eq!(reply["name"], "notion");
    assert_eq!(reply["signIn"], true);
    assert!(r.log().contains("https://mcp.notion.com/mcp"));
    let gone = r
        .call(
            &app_caller(),
            ops::CLAUDE_MCP_REMOVE,
            json!({"name": "notion", "project": r.project()}),
        )
        .unwrap();
    assert_eq!(gone["removed"], true);
    assert!(r.log().contains("mcp\nremove\nnotion"));
}

#[test]
fn an_agent_request_opens_a_card_and_changes_nothing_until_the_app_applies_it() {
    let r = rig("card", Duration::from_secs(30));
    let id = r.card(docs(&r.project()));
    assert!(r.log().is_empty());
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, CLAUDE_MCP);
    assert_eq!(row.change["apply"]["op"], ops::CLAUDE_MCP_ADD);
    assert!(!row.change.to_string().contains(SECRET));
    assert_eq!(row.facts[0]["args"]["secrets"], "docs-token");
    let done = r.apply(&id).unwrap();
    assert_eq!(done["added"], true);
    assert!(r.log().contains("mcp\nadd\n"));
    let id = r.card(json!({"action": "remove", "name": "docs", "project": r.project()}));
    r.apply(&id).unwrap();
    assert!(r.log().contains("mcp\nremove\ndocs"));
}

#[test]
fn a_request_for_a_vault_entry_that_is_missing_is_refused() {
    let r = rig("missing", Duration::from_secs(30));
    let mut body = docs(&r.project());
    body["spec"]["env"] = json!([{"key": "DOCS_TOKEN", "vault": "missing"}]);
    let err = r
        .call(&agent_caller(), ops::CLAUDE_MCP_REQUEST, body)
        .unwrap_err();
    assert!(err.message.contains("isn't in the Vault"), "{err:?}");
}

#[test]
fn a_card_for_something_else_is_refused_and_only_the_app_applies() {
    let r = rig("other", Duration::from_secs(30));
    let id = r.card(json!({"action": "remove", "name": "docs", "project": r.project()}));
    let mut args = json!({"name": "other", "project": r.project(), "consentId": id});
    let err = Cited::apply(
        &*r.mcp,
        &app_caller(),
        ops::CLAUDE_MCP_REMOVE,
        &args,
        &|_| Ok(json!({})),
    )
    .unwrap_err();
    assert!(err.message.contains("for something else"), "{err:?}");
    args["name"] = json!("docs");
    let err = Cited::apply(
        &*r.mcp,
        &agent_caller(),
        ops::CLAUDE_MCP_REMOVE,
        &args,
        &|_| Ok(json!({})),
    )
    .unwrap_err();
    assert!(format!("{err:?}").contains("app"), "{err:?}");
}

#[test]
fn a_key_repeats_the_same_card_and_refuses_a_different_request() {
    let r = rig("key", Duration::from_secs(30));
    let mut body = json!({"action": "login", "name": "notion", "project": r.project()});
    body["consent"] = json!({"key": "k1"});
    let first = r.card(body.clone());
    let again = r.card(body.clone());
    assert_eq!(first, again);
    body["name"] = json!("linear");
    let err = r
        .call(&agent_caller(), ops::CLAUDE_MCP_REQUEST, body)
        .unwrap_err();
    assert_eq!(err.data.as_ref().unwrap()["reason"], "key_reused");
}

#[test]
fn a_login_runs_in_a_terminal_opens_the_unescaped_url_and_ends_signed_in() {
    let r = rig("login", Duration::from_secs(30));
    let started = r
        .call(
            &app_caller(),
            ops::CLAUDE_MCP_LOGIN,
            json!({"name": "notion", "project": r.project()}),
        )
        .unwrap();
    assert_eq!(started["state"], "waiting");
    let done = r.login_state("notion");
    assert_eq!(done["state"], "signed_in", "{done}");
    let urls = r.opened.0.lock().unwrap().clone();
    assert_eq!(
        urls,
        ["https://mcp.notion.com/authorize?response_type=code&client_id=abc&state=1"]
    );
    assert!(r.log().contains("--no-browser"));
}

#[test]
fn a_login_past_its_deadline_fails_with_a_reason() {
    let r = rig("late", Duration::from_millis(300));
    r.call(
        &app_caller(),
        ops::CLAUDE_MCP_LOGIN,
        json!({"name": "notion", "project": r.project()}),
    )
    .unwrap();
    let done = r.login_state("notion");
    assert_eq!(done["state"], "failed", "{done}");
    assert!(!done["reason"].as_str().unwrap_or_default().is_empty());
}

#[test]
fn a_bad_name_or_a_folder_that_isnt_one_is_refused() {
    let r = rig("bad", Duration::from_secs(30));
    let err = r
        .call(
            &app_caller(),
            ops::CLAUDE_MCP_REMOVE,
            json!({"name": "-x y", "project": r.project()}),
        )
        .unwrap_err();
    assert_eq!(err.message, cm::BAD_NAME);
    let err = r
        .call(
            &app_caller(),
            ops::CLAUDE_MCP_LIST,
            json!({"project": "/nonexistent/folder"}),
        )
        .unwrap_err();
    assert!(err.message.contains("isn't a folder"), "{err:?}");
}
