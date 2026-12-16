use super::*;
use crate::limits_ops_tests::TempDir;
use notchling_engine::github::write::WriteResponse;
use notchling_engine::github::Repo;
use notchling_local_api::{ClientKind, Tier};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub(crate) const PEM: &str =
    "-----BEGIN RSA PRIVATE KEY-----\nFAKEKEYBYTESnotreal0123456789\n-----END RSA PRIVATE KEY-----\n";
const KEY_BYTES: &str = "FAKEKEYBYTESnotreal0123456789";
const CLIENT_SECRET: &str = "fakeclientsecret0123456789abcdef";
const WEBHOOK_SECRET: &str = "fakewebhooksecret0123456789abcdef";
const JWT: &str = "fake.jwt.value";
const INSTALL_TOKEN: &str = "ghs_faketoken0123";

#[derive(Default)]
pub(crate) struct FakeVault {
    keys: Mutex<HashMap<(String, String), String>>,
    pub(crate) off: std::sync::atomic::AtomicBool,
}

impl KeyVault for FakeVault {
    fn ready(&self) -> bool {
        !self.off.load(std::sync::atomic::Ordering::Relaxed)
    }
    fn has(&self, org: &str, entry: &str) -> bool {
        self.keys
            .lock()
            .unwrap()
            .contains_key(&(org.into(), entry.into()))
    }
    fn save(&self, org: &str, entry: &str, pem: &Zeroizing<String>) -> Result<(), String> {
        if !self.ready() {
            return Err("vault_off".into());
        }
        let mut keys = self.keys.lock().unwrap();
        if keys.keys().any(|(_, name)| name == entry) {
            return Err("exists".into());
        }
        keys.insert((org.into(), entry.into()), pem.to_string());
        Ok(())
    }
    fn read(&self, org: &str, entry: &str) -> Result<Zeroizing<String>, String> {
        self.keys
            .lock()
            .unwrap()
            .get(&(org.into(), entry.into()))
            .map(|k| Zeroizing::new(k.clone()))
            .ok_or_else(|| "none".into())
    }
    fn remove(&self, org: &str, entry: &str) -> Result<(), String> {
        self.keys
            .lock()
            .unwrap()
            .remove(&(org.into(), entry.into()));
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct FakeCards(Mutex<Vec<Item>>);

impl Cards for FakeCards {
    fn raise(&self, item: Item) {
        self.0.lock().unwrap().push(item);
    }
}

pub(crate) struct FakeGitHub {
    pub(crate) calls: Mutex<Vec<(String, String, String)>>,
    permissions: Mutex<Value>,
    selection: Mutex<&'static str>,
    suspended: Mutex<bool>,
    pub(crate) hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl WriteTransport for FakeGitHub {
    fn send(
        &self,
        method: &'static str,
        path: &str,
        _body: Option<&Value>,
        bearer: &str,
    ) -> Result<WriteResponse, GhError> {
        self.calls
            .lock()
            .unwrap()
            .push((method.into(), path.into(), bearer.into()));
        let (status, body) = if path.starts_with("/app-manifests/") {
            (
                201,
                json!({
                    "id": 4242, "slug": "personal-notchling",
                    "owner": {"login": "octo", "type": "User"},
                    "client_id": "Iv1.fake", "client_secret": CLIENT_SECRET,
                    "webhook_secret": WEBHOOK_SECRET, "pem": PEM,
                    "permissions": {"metadata": "read", "administration": "write"},
                }),
            )
        } else if path == "/app" && bearer == JWT {
            (
                200,
                json!({"id": 4242, "slug": "linked-notchling",
                       "owner": {"login": "acme", "type": "Organization"}}),
            )
        } else if path.starts_with("/repos/") && bearer == JWT {
            let hook = self.hook.lock().unwrap().take();
            if let Some(hook) = hook {
                hook();
            }
            let tail = path
                .trim_start_matches("/repos/")
                .trim_end_matches("/installation");
            let (owner, name) = tail.split_once('/').unwrap_or_default();
            let all = *self.selection.lock().unwrap() == "all";
            let known = if all {
                name != "ghost"
            } else {
                ["alpha", "beta"].contains(&name)
            };
            if owner.eq_ignore_ascii_case("octo") && known {
                (
                    200,
                    json!({"id": 7, "account": {"login": "octo", "type": "User"},
                    "repository_selection": *self.selection.lock().unwrap(),
                    "suspended_at": if *self.suspended.lock().unwrap() {
                        json!("2026-12-01T00:00:00Z")
                    } else {
                        Value::Null
                    }}),
                )
            } else {
                (404, json!({"message": "Not Found"}))
            }
        } else if path == "/app/installations/7/access_tokens" && bearer == JWT {
            (201, json!({"token": INSTALL_TOKEN}))
        } else if path.starts_with("/installation/repositories") && bearer == INSTALL_TOKEN {
            (
                200,
                json!({"total_count": 2, "repositories": [
                    {"full_name": "octo/beta", "private": true, "archived": false,
                     "default_branch": "trunk"},
                    {"full_name": "octo/alpha", "private": false, "archived": true,
                     "default_branch": "main"},
                ]}),
            )
        } else if path.starts_with("/app/installations") && bearer == JWT {
            (
                200,
                json!([{"id": 7, "account": {"login": "octo", "type": "User"},
                "repository_selection": *self.selection.lock().unwrap(),
                "permissions": *self.permissions.lock().unwrap(),
                "suspended_at": if *self.suspended.lock().unwrap() {
                    json!("2026-12-01T00:00:00Z")
                } else {
                    Value::Null
                }}]),
            )
        } else {
            (401, json!({"message": "Bad credentials"}))
        };
        Ok(WriteResponse {
            status,
            body: body.to_string().into_bytes(),
        })
    }
}

pub(crate) struct Rig {
    pub(crate) dir: TempDir,
    pub(crate) ops: Arc<GithubAppOps>,
    pub(crate) vault: Arc<FakeVault>,
    pub(crate) cards: Arc<FakeCards>,
    pub(crate) gh: Arc<FakeGitHub>,
}

pub(crate) fn rig(tag: &str) -> Rig {
    let dir = TempDir::new(tag);
    let data = dir.path("notchling");
    std::fs::create_dir_all(&data).unwrap();
    let vault = Arc::new(FakeVault::default());
    let cards = Arc::new(FakeCards::default());
    let gh = Arc::new(FakeGitHub {
        calls: Mutex::default(),
        selection: Mutex::new("all"),
        suspended: Mutex::new(false),
        hook: Mutex::new(None),
        permissions: Mutex::new(
            json!({"metadata": "read", "issues": "read", "contents": "read",
                                       "pull_requests": "write"}),
        ),
    });
    let signer: Signer = Arc::new(|_app: &str, key: &str| {
        if key == PEM {
            Ok(Zeroizing::new(JWT.to_string()))
        } else {
            Err(GhError::Invalid("key"))
        }
    });
    let ops = GithubAppOps::new(
        Organizations::new(&data),
        data,
        vault.clone(),
        gh.clone(),
        cards.clone(),
        signer,
        Arc::new(|| 1_000),
    );
    ops.bind_scope(Arc::new(|c: &Caller| {
        (c.tier == Tier::Agent).then(|| PERSONAL_ID.to_string())
    }));
    Rig {
        dir,
        ops,
        vault,
        cards,
        gh,
    }
}

fn reason(e: &ApiError) -> Option<&str> {
    e.data.as_ref().and_then(|d| d["reason"].as_str())
}

fn caller(tier: Tier) -> Caller {
    Caller {
        tier,
        client: if tier == Tier::App {
            ClientKind::App
        } else {
            ClientKind::Cli
        },
        peer: None,
        pid: None,
    }
}

impl Rig {
    pub(crate) fn call(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.ops.call(&caller(Tier::App), op, &args)
    }

    fn files_hold(&self, needle: &str) -> bool {
        fn walk(dir: &std::path::Path, needle: &[u8]) -> bool {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .any(|e| {
                    let p = e.path();
                    if p.is_dir() {
                        walk(&p, needle)
                    } else {
                        std::fs::read(&p)
                            .map(|b| b.windows(needle.len()).any(|w| w == needle))
                            .unwrap_or(false)
                    }
                })
        }
        walk(self.dir.root(), needle.as_bytes())
    }
}

fn http_get(url: &str) -> String {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, target) = rest.split_at(rest.find('/').unwrap());
    let mut stream = TcpStream::connect(host).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(stream, "GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
    let mut out = String::new();
    let _ = stream.read_to_string(&mut out);
    out
}

fn wait_done(r: &Rig) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let got = r.call(ops::GITHUB_APP_GET, json!({})).unwrap();
        if got["pending"]["state"] != "waiting" || Instant::now() > deadline {
            return got;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn tiers_keep_create_link_and_forget_for_the_app() {
    let r = rig("gh-tiers");
    let g: &dyn OpGroup = r.ops.as_ref();
    assert_eq!(g.spec(ops::GITHUB_APP_GET), Some(OpSpec::AGENT_READ));
    assert_eq!(g.spec(ops::GITHUB_PERMISSIONS), Some(OpSpec::AGENT_READ));
    assert_eq!(g.spec(ops::GITHUB_APP_CHECK), Some(OpSpec::AGENT_ACTS));
    for op in [
        ops::GITHUB_APP_CREATE,
        ops::GITHUB_APP_CREATE_PASTE,
        ops::GITHUB_APP_LINK,
        ops::GITHUB_APP_FORGET,
    ] {
        assert_eq!(g.spec(op).map(|s| s.tier), Some(Tier::App), "{op}");
    }
}

#[test]
fn get_without_a_bot_says_none() {
    let r = rig("gh-none");
    let got = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_APP_GET, &json!({}))
        .unwrap();
    assert_eq!(got["app"], Value::Null);
    assert_eq!(got["org"], "personal");
}

#[test]
fn link_needs_the_key_in_the_vault_and_saves_nothing_without_it() {
    let r = rig("gh-link-nokey");
    let e = r
        .call(
            ops::GITHUB_APP_LINK,
            json!({"appId": "4242", "keyEntry": "github-notchling-agents-app-key"}),
        )
        .unwrap_err();
    assert_eq!(reason(&e), Some("no_key"));
    assert_eq!(
        r.call(ops::GITHUB_APP_GET, json!({})).unwrap()["app"],
        Value::Null
    );
    assert!(r.gh.calls.lock().unwrap().is_empty());
}

#[test]
fn link_lists_installations_and_cards_a_missing_permission_once() {
    let r = rig("gh-link");
    r.vault
        .save(
            "personal",
            "github-notchling-agents-app-key",
            &Zeroizing::new(PEM.into()),
        )
        .unwrap();
    let got = r
        .call(
            ops::GITHUB_APP_LINK,
            json!({"appId": "4242", "keyEntry": "github-notchling-agents-app-key"}),
        )
        .unwrap();
    assert_eq!(got["app"]["madeBy"], "existing");
    assert_eq!(got["installations"][0]["account"], "octo");
    let missing = got["installations"][0]["missing"].as_array().unwrap();
    assert_eq!(missing.len(), 2);
    for gap in missing {
        assert_eq!(gap["permission"], "issues");
        assert_eq!(gap["access"], "write");
    }
    assert_eq!(r.cards.0.lock().unwrap().len(), 1);
    r.ops
        .call(&caller(Tier::Agent), ops::GITHUB_APP_CHECK, &json!({}))
        .unwrap();
    assert_eq!(r.cards.0.lock().unwrap().len(), 1);
    let perms = r.call(ops::GITHUB_PERMISSIONS, json!({})).unwrap();
    assert_eq!(perms["needed"]["issues"], "write");
    assert!(!got.to_string().contains(KEY_BYTES));
    assert!(!perms.to_string().contains(KEY_BYTES));
}

#[test]
fn create_then_paste_puts_the_key_in_the_vault_and_nowhere_else() {
    let r = rig("gh-create-paste");
    let started = r
        .call(ops::GITHUB_APP_CREATE, json!({"owner": "octo"}))
        .unwrap();
    let start = started["startUrl"].as_str().unwrap().to_string();
    assert!(start.starts_with("http://127.0.0.1:"));
    let page = http_get(&start);
    assert!(page.starts_with("HTTP/1.1 200"));
    assert!(page.contains("https://github.com/settings/apps/new?state="));
    assert!(page.contains("&quot;active&quot;:false"));
    let state = start.split("state=").nth(1).unwrap().to_string();
    let wrong = r
        .call(
            ops::GITHUB_APP_CREATE_PASTE,
            json!({"address": format!("http://127.0.0.1:1/github/app/done?code=c1&state={}", "0".repeat(64))}),
        )
        .unwrap_err();
    assert_eq!(reason(&wrong), Some("wrong_state"));
    let got = r
        .call(
            ops::GITHUB_APP_CREATE_PASTE,
            json!({"address": format!("http://127.0.0.1:1/github/app/done?code=c1&state={state}")}),
        )
        .unwrap();
    assert_eq!(got["pending"]["state"], "done");
    assert_eq!(got["app"]["login"], "personal-notchling[bot]");
    assert_eq!(got["app"]["keyEntry"], "github-personal-app-key");
    assert_eq!(
        r.vault
            .read("personal", "github-personal-app-key")
            .unwrap()
            .as_str(),
        PEM
    );
    let reply = got.to_string();
    for secret in [KEY_BYTES, CLIENT_SECRET, WEBHOOK_SECRET] {
        assert!(!reply.contains(secret));
        assert!(!r.files_hold(secret), "{secret} on disk");
    }
    let conversion = r.gh.calls.lock().unwrap()[0].clone();
    assert_eq!(conversion.1, "/app-manifests/c1/conversions");
    assert_eq!(conversion.2, "");
}

#[test]
fn create_finishes_when_github_comes_back_to_the_receiver() {
    let r = rig("gh-create-loop");
    let started = r.call(ops::GITHUB_APP_CREATE, json!({})).unwrap();
    let start = started["startUrl"].as_str().unwrap().to_string();
    let state = start.split("state=").nth(1).unwrap().to_string();
    let port_end = start.find("/github").unwrap();
    let done = format!(
        "{}/github/app/done?code=c2&state={state}",
        &start[..port_end]
    );
    let reply = http_get(&done);
    assert!(reply.starts_with("HTTP/1.1 200"));
    let got = wait_done(&r);
    assert_eq!(got["pending"]["state"], "done");
    assert_eq!(got["app"]["appId"], "4242");
    assert!(r.call(ops::GITHUB_APP_CREATE, json!({})).is_err());
}

#[test]
fn forget_clears_the_bot_and_removes_the_key_only_when_asked() {
    let r = rig("gh-forget");
    r.vault
        .save("personal", "kept-key", &Zeroizing::new(PEM.into()))
        .unwrap();
    r.call(
        ops::GITHUB_APP_LINK,
        json!({"appId": "1", "keyEntry": "kept-key"}),
    )
    .unwrap();
    let out = r.call(ops::GITHUB_APP_FORGET, json!({})).unwrap();
    assert_eq!(out["keyRemoved"], false);
    assert!(r.vault.has("personal", "kept-key"));
    assert_eq!(
        r.call(ops::GITHUB_APP_GET, json!({})).unwrap()["app"],
        Value::Null
    );
    r.call(
        ops::GITHUB_APP_LINK,
        json!({"appId": "1", "keyEntry": "kept-key"}),
    )
    .unwrap();
    let out = r
        .call(ops::GITHUB_APP_FORGET, json!({"keepKey": false}))
        .unwrap();
    assert_eq!(out["keyRemoved"], true);
    assert!(!r.vault.has("personal", "kept-key"));
}

pub(crate) fn suspend(r: &Rig) {
    *r.gh.suspended.lock().unwrap() = true;
}

pub(crate) fn select(r: &Rig) {
    *r.gh.selection.lock().unwrap() = "selected";
}

pub(crate) fn linked(r: &Rig) {
    r.vault
        .save("personal", "github-key", &Zeroizing::new(PEM.into()))
        .unwrap();
    r.call(
        ops::GITHUB_APP_LINK,
        json!({"appId": "4242", "keyEntry": "github-key"}),
    )
    .unwrap();
}

#[test]
fn hourly_refresh_reads_installations_through_the_fake_client_only() {
    let r = rig("gh-hourly");
    assert_eq!(r.ops.refresh_all(), 0);
    assert!(r.gh.calls.lock().unwrap().is_empty());
    linked(&r);
    let before = r.gh.calls.lock().unwrap().len();
    *r.gh.permissions.lock().unwrap() = json!({"metadata": "read", "issues": "write",
        "contents": "read", "pull_requests": "write"});
    assert_eq!(r.ops.refresh_all(), 1);
    let calls = r.gh.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), before + 1);
    assert!(calls[before].1.starts_with("/app/installations"));
    assert_eq!(calls[before].2, JWT);
    let got = r.call(ops::GITHUB_APP_GET, json!({})).unwrap();
    assert!(got["installations"][0]["missing"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn refresh_is_due_once_an_hour() {
    let r = rig("gh-due");
    assert!(r.ops.refresh_due(5_000));
    assert!(!r.ops.refresh_due(5_000 + REFRESH_EVERY_MS - 1));
    assert!(r.ops.refresh_due(5_000 + REFRESH_EVERY_MS));
}

#[test]
fn flow_is_linked_once_the_bot_is_saved() {
    let r = rig("gh-flow");
    assert_eq!(r.ops.flow("personal"), Flow::Open);
    linked(&r);
    assert_eq!(r.ops.flow("personal"), Flow::Linked);
}

fn cards_with(r: &Rig, prefix: &str) -> Vec<Item> {
    r.cards
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.id.starts_with(prefix))
        .cloned()
        .collect()
}

fn paste(r: &Rig, code: &str) -> Result<Value, ApiError> {
    let started = r.call(ops::GITHUB_APP_CREATE, json!({})).unwrap();
    let start = started["startUrl"].as_str().unwrap().to_string();
    let state = start.split("state=").nth(1).unwrap().to_string();
    r.call(
        ops::GITHUB_APP_CREATE_PASTE,
        json!({"address": format!("http://127.0.0.1:1/github/app/done?code={code}&state={state}")}),
    )
}

#[test]
fn create_and_link_are_refused_while_the_vault_is_off() {
    let r = rig("gh-vault-off");
    r.vault
        .off
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let e = r.call(ops::GITHUB_APP_CREATE, json!({})).unwrap_err();
    assert_eq!(reason(&e), Some("vault_off"));
    let e = r
        .call(
            ops::GITHUB_APP_LINK,
            json!({"appId": "1", "keyEntry": "kept-key"}),
        )
        .unwrap_err();
    assert_eq!(reason(&e), Some("vault_off"));
    assert_eq!(
        r.call(ops::GITHUB_APP_GET, json!({})).unwrap()["pending"],
        Value::Null
    );
}

#[test]
fn link_never_replaces_a_bot() {
    let r = rig("gh-link-twice");
    linked(&r);
    r.vault
        .save("personal", "other-key", &Zeroizing::new(PEM.into()))
        .unwrap();
    let e = r
        .call(
            ops::GITHUB_APP_LINK,
            json!({"appId": "9", "keyEntry": "other-key"}),
        )
        .unwrap_err();
    assert_eq!(reason(&e), Some("has_app"));
    let got = r.call(ops::GITHUB_APP_GET, json!({})).unwrap();
    assert_eq!(got["app"]["appId"], "4242");
}

#[test]
fn a_flow_that_ends_after_a_bot_was_linked_saves_nothing() {
    let r = rig("gh-convert-race");
    let started = r.call(ops::GITHUB_APP_CREATE, json!({})).unwrap();
    let start = started["startUrl"].as_str().unwrap().to_string();
    let state = start.split("state=").nth(1).unwrap().to_string();
    linked(&r);
    let got = r
        .call(
            ops::GITHUB_APP_CREATE_PASTE,
            json!({"address": format!("http://127.0.0.1:1/github/app/done?code=c3&state={state}")}),
        )
        .unwrap();
    assert_eq!(got["pending"]["reason"], "has_app");
    assert_eq!(got["app"]["appId"], "4242");
    assert!(!r.vault.has("personal", "github-personal-app-key"));
    assert!(r
        .gh
        .calls
        .lock()
        .unwrap()
        .iter()
        .all(|c| !c.1.starts_with("/app-manifests/")));
}

#[test]
fn a_new_bot_never_overwrites_a_kept_key() {
    let r = rig("gh-free-name");
    r.vault
        .save(
            "personal",
            "github-personal-app-key",
            &Zeroizing::new("old".into()),
        )
        .unwrap();
    let got = paste(&r, "c4").unwrap();
    assert_eq!(got["app"]["keyEntry"], "github-personal-app-key-2");
    assert_eq!(
        r.vault
            .read("personal", "github-personal-app-key")
            .unwrap()
            .as_str(),
        "old"
    );
    assert_eq!(
        r.vault
            .read("personal", "github-personal-app-key-2")
            .unwrap()
            .as_str(),
        PEM
    );
}

#[test]
fn extra_grants_raise_a_card_once_on_convert_and_on_refresh() {
    let r = rig("gh-extra");
    paste(&r, "c5").unwrap();
    let after_convert = cards_with(&r, EXTRA_PREFIX);
    assert_eq!(after_convert.len(), 1);
    assert_eq!(
        after_convert[0].id,
        "github-app-extra:personal:app:administration"
    );
    let r2 = rig("gh-extra-link");
    *r2.gh.permissions.lock().unwrap() =
        json!({"metadata": "read", "secrets": "read", "actions": "read"});
    linked(&r2);
    r2.ops.refresh_all();
    let extra = cards_with(&r2, EXTRA_PREFIX);
    assert_eq!(extra.len(), 1, "{extra:?}");
    assert_eq!(extra[0].id, "github-app-extra:personal:7:secrets");
}

#[test]
fn an_agents_check_never_reads_the_key() {
    let r = rig("gh-check-agent");
    linked(&r);
    let calls = r.gh.calls.lock().unwrap().len();
    let got = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_APP_CHECK, &json!({}))
        .unwrap();
    assert_eq!(got["live"], false);
    assert_eq!(got["app"]["appId"], "4242");
    assert_eq!(r.gh.calls.lock().unwrap().len(), calls);
    let live = r.call(ops::GITHUB_APP_CHECK, json!({})).unwrap();
    assert_eq!(live["live"], true);
    assert_eq!(r.gh.calls.lock().unwrap().len(), calls + 1);
}

#[test]
fn a_live_check_resumes_the_organizations_signed_out_poll() {
    let r = rig("gh-check-resume");
    linked(&r);
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = asked.clone();
    r.ops.bind_resume(Arc::new(move |org: &str| {
        seen.lock().unwrap().push(org.to_string());
        2
    }));
    let agent = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_APP_CHECK, &json!({}))
        .unwrap();
    assert_eq!(agent["resumed"], 0);
    assert!(asked.lock().unwrap().is_empty());
    let live = r.call(ops::GITHUB_APP_CHECK, json!({})).unwrap();
    assert_eq!(live["resumed"], 2);
    assert_eq!(*asked.lock().unwrap(), [PERSONAL_ID]);
}

#[test]
fn the_pasted_address_never_comes_back() {
    let r = rig("gh-paste-private");
    let code = "pastedcode9f8e7d";
    let started = r.call(ops::GITHUB_APP_CREATE, json!({})).unwrap();
    let start = started["startUrl"].as_str().unwrap().to_string();
    let state = start.split("state=").nth(1).unwrap().to_string();
    let bad = format!(
        "http://127.0.0.1:1/github/app/done?code={code}&state={}",
        "1".repeat(64)
    );
    let e = r
        .call(ops::GITHUB_APP_CREATE_PASTE, json!({"address": bad}))
        .unwrap_err();
    let said = format!("{e:?}");
    assert!(
        !said.contains(code) && !said.contains(&"1".repeat(64)),
        "{said}"
    );
    let good = format!("http://127.0.0.1:1/github/app/done?code={code}&state={state}");
    let got = r
        .call(ops::GITHUB_APP_CREATE_PASTE, json!({"address": good}))
        .unwrap()
        .to_string();
    assert!(!got.contains(code) && !got.contains(&state), "{got}");
    assert!(!r.files_hold(code));
    assert!(!r.files_hold(&state));
    for file in [
        "github_app_ops.rs",
        "github_app_receiver.rs",
        "github_app_asks.rs",
        "github_app_vault.rs",
    ] {
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("src")
                .join(file),
        )
        .unwrap();
        for call in [
            "println!",
            "eprintln!",
            "dbg!",
            "tracing::",
            "log::",
            "emit(",
        ] {
            assert!(!text.contains(call), "{file} has {call}");
        }
    }
}

#[test]
fn link_reads_the_slug_and_owner_from_github_with_the_jwt() {
    let r = rig("gh-link-info");
    linked(&r);
    let got = r.call(ops::GITHUB_APP_GET, json!({})).unwrap();
    assert_eq!(got["app"]["slug"], "linked-notchling");
    assert_eq!(got["app"]["login"], "linked-notchling[bot]");
    assert_eq!(got["app"]["owner"], "acme");
    assert_eq!(got["app"]["ownerKind"], "organization");
    assert_eq!(
        got["app"]["permissionsUrl"],
        "https://github.com/organizations/acme/settings/apps/linked-notchling/permissions"
    );
    assert!(got["app"]["installUrl"]
        .as_str()
        .unwrap()
        .contains("linked-notchling"));
    let calls = r.gh.calls.lock().unwrap().clone();
    assert!(calls
        .iter()
        .any(|c| c.0 == "GET" && c.1 == "/app" && c.2 == JWT));
}

#[test]
fn a_live_check_fills_what_a_migrated_app_lacks() {
    let r = rig("gh-fill");
    r.vault
        .save("personal", "github-key", &Zeroizing::new(PEM.into()))
        .unwrap();
    let mut app = GithubApp::existing("4242", "github-key", 5);
    app.login = Some("notchling-agents[bot]".into());
    app.slug = Some("notchling-agents".into());
    r.ops.orgs.set_github_app("personal", Some(app)).unwrap();
    let got = r.call(ops::GITHUB_APP_CHECK, json!({})).unwrap();
    assert_eq!(got["app"]["ownerKind"], "organization");
    assert_eq!(got["app"]["owner"], "acme");
    let before = r.gh.calls.lock().unwrap().len();
    r.call(ops::GITHUB_APP_CHECK, json!({})).unwrap();
    let calls = r.gh.calls.lock().unwrap().clone();
    assert!(calls[before..].iter().all(|c| c.1 != "/app"));
}

#[test]
fn two_flows_finishing_together_keep_one_bot() {
    let r = rig("gh-cas");
    let first = GithubApp::existing("1", "a-key", 1);
    let second = GithubApp::existing("2", "b-key", 2);
    let both: Vec<bool> = std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            r.ops
                .orgs
                .set_github_app_if_none("personal", first.clone())
                .unwrap()
        });
        let b = scope.spawn(|| {
            r.ops
                .orgs
                .set_github_app_if_none("personal", second.clone())
                .unwrap()
        });
        vec![a.join().unwrap(), b.join().unwrap()]
    });
    assert_eq!(both.iter().filter(|set| **set).count(), 1);
    let kept = r.call(ops::GITHUB_APP_GET, json!({})).unwrap()["app"]["appId"].clone();
    assert_eq!(kept, if both[0] { "1" } else { "2" });
}

#[test]
fn repos_lists_what_each_installation_reaches_through_a_minimal_token() {
    let r = rig("gh-repos");
    linked(&r);
    *r.gh.selection.lock().unwrap() = "selected";
    let got = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_REPOS, &json!({}))
        .unwrap();
    let install = &got["installations"][0];
    assert_eq!(install["account"], "octo");
    assert_eq!(install["allRepos"], false);
    assert_eq!(install["repos"][0]["repo"], "octo/alpha");
    assert_eq!(install["repos"][0]["archived"], true);
    assert_eq!(install["repos"][1]["repo"], "octo/beta");
    assert_eq!(install["repos"][1]["private"], true);
    assert_eq!(install["repos"][1]["defaultBranch"], "trunk");
    assert_eq!(install["truncated"], false);
    assert!(!r.files_hold(INSTALL_TOKEN));
}

#[test]
fn repos_without_a_bot_is_refused() {
    let r = rig("gh-repos-noapp");
    let e = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_REPOS, &json!({}))
        .unwrap_err();
    assert_eq!(reason(&e), Some("no_app"));
    assert!(r.gh.calls.lock().unwrap().is_empty());
}

#[test]
fn grants_name_what_each_feature_needs_and_what_is_missing_without_calling_github() {
    let r = rig("gh-grants");
    linked(&r);
    let before = r.gh.calls.lock().unwrap().len();
    let got = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_GRANTS, &json!({}))
        .unwrap();
    assert_eq!(r.gh.calls.lock().unwrap().len(), before);
    assert_eq!(got["app"], true);
    let features = got["features"].as_array().unwrap();
    assert!(!features.is_empty());
    let with_gap = features
        .iter()
        .find(|f| {
            !f["installations"][0]["missing"]
                .as_array()
                .unwrap()
                .is_empty()
        })
        .unwrap();
    assert_eq!(with_gap["ok"], false);
    assert!(with_gap["needs"].as_object().unwrap().len() >= 2);
    let gap = &with_gap["installations"][0]["missing"][0];
    assert_eq!(gap["permission"], "issues");
    let fine = features.iter().find(|f| f["ok"] == true);
    assert!(fine.is_some());
}

#[test]
fn grants_without_a_bot_say_so() {
    let r = rig("gh-grants-noapp");
    let got = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_GRANTS, &json!({}))
        .unwrap();
    assert_eq!(got["app"], false);
    assert!(got["features"][0]["installations"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(got["features"][0]["ok"], false);
}

#[test]
fn reaches_accepts_an_all_repos_install_for_its_account_only() {
    let r = rig("gh-reaches-all");
    linked(&r);
    let mine = Repo::parse("Octo/anything").unwrap();
    assert!(r.ops.reaches("personal", &mine).is_ok());
    let other = Repo::parse("stranger/thing").unwrap();
    let e = r.ops.reaches("personal", &other).unwrap_err();
    assert_eq!(reason(&e), Some("not_reachable"));
}

#[test]
fn reaches_asks_github_for_a_selected_install_too() {
    let r = rig("gh-reaches-selected");
    *r.gh.selection.lock().unwrap() = "selected";
    linked(&r);
    assert!(r
        .ops
        .reaches("personal", &Repo::parse("octo/alpha").unwrap())
        .is_ok());
    let e = r
        .ops
        .reaches("personal", &Repo::parse("octo/gamma").unwrap())
        .unwrap_err();
    assert_eq!(reason(&e), Some("not_reachable"));
}

#[test]
fn reaches_asks_github_about_the_repository_and_refuses_one_it_does_not_know() {
    let r = rig("gh-reaches-ghost");
    linked(&r);
    let e = r
        .ops
        .reaches("personal", &Repo::parse("octo/ghost").unwrap())
        .unwrap_err();
    assert_eq!(reason(&e), Some("not_reachable"));
    let calls = r.gh.calls.lock().unwrap().clone();
    let last = calls.last().unwrap();
    assert_eq!(last.1, "/repos/octo/ghost/installation");
    assert_eq!(last.2, JWT);
}

#[test]
fn reaches_refuses_a_suspended_installation() {
    let r = rig("gh-reaches-suspended");
    linked(&r);
    suspend(&r);
    let e = r
        .ops
        .reaches("personal", &Repo::parse("octo/alpha").unwrap())
        .unwrap_err();
    assert_eq!(reason(&e), Some("not_reachable"));
}

#[test]
fn grants_are_not_ok_when_every_installation_is_suspended() {
    let r = rig("gh-grants-suspended");
    linked(&r);
    *r.gh.permissions.lock().unwrap() = json!({"metadata": "read", "issues": "write",
        "contents": "read", "pull_requests": "write", "checks": "write", "statuses": "write"});
    r.call(ops::GITHUB_APP_CHECK, json!({})).unwrap();
    let before = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_GRANTS, &json!({}))
        .unwrap();
    assert!(before["features"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["ok"] == true));
    suspend(&r);
    r.call(ops::GITHUB_APP_CHECK, json!({})).unwrap();
    let after = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_GRANTS, &json!({}))
        .unwrap();
    assert!(after["features"]
        .as_array()
        .unwrap()
        .iter()
        .all(|f| f["ok"] == false));
}

#[test]
fn repos_and_grants_stay_inside_the_callers_organization() {
    let r = rig("gh-scope");
    linked(&r);
    r.ops.bind_scope(Arc::new(|c: &Caller| {
        (c.tier == Tier::Agent).then(|| "work".to_string())
    }));
    let calls_before = r.gh.calls.lock().unwrap().len();
    for op in [ops::GITHUB_REPOS, ops::GITHUB_GRANTS] {
        let e = r
            .ops
            .call(&caller(Tier::Agent), op, &json!({"org": "personal"}))
            .unwrap_err();
        assert_eq!(reason(&e), Some("no_organization"), "{op}");
    }
    assert_eq!(r.gh.calls.lock().unwrap().len(), calls_before);
    let own = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_REPOS, &json!({}))
        .unwrap_err();
    assert!(own.message.contains("work"));
}

#[test]
fn a_caller_without_an_organization_is_refused_below_app_tier() {
    let r = rig("gh-no-org");
    linked(&r);
    r.ops.bind_scope(Arc::new(|_: &Caller| None));
    let calls_before = r.gh.calls.lock().unwrap().len();
    for op in [
        ops::GITHUB_REPOS,
        ops::GITHUB_GRANTS,
        ops::GITHUB_APP_GET,
        ops::GITHUB_PERMISSIONS,
        ops::GITHUB_APP_CHECK,
    ] {
        for args in [
            json!({}),
            json!({"org": "personal"}),
            json!({"org": "other"}),
        ] {
            let e = r.ops.call(&caller(Tier::Agent), op, &args).unwrap_err();
            assert_eq!(reason(&e), Some("no_organization"), "{op} {args}");
        }
    }
    assert_eq!(r.gh.calls.lock().unwrap().len(), calls_before);
    assert!(r
        .ops
        .call(&caller(Tier::App), ops::GITHUB_APP_GET, &json!({}))
        .is_ok());
}

#[test]
fn app_get_permissions_and_check_stay_inside_the_callers_organization() {
    let r = rig("gh-scope-reads");
    linked(&r);
    r.ops.bind_scope(Arc::new(|c: &Caller| {
        (c.tier == Tier::Agent).then(|| PERSONAL_ID.to_string())
    }));
    for op in [
        ops::GITHUB_APP_GET,
        ops::GITHUB_PERMISSIONS,
        ops::GITHUB_APP_CHECK,
    ] {
        let e = r
            .ops
            .call(&caller(Tier::Agent), op, &json!({"org": "work"}))
            .unwrap_err();
        assert_eq!(reason(&e), Some("no_organization"), "{op}");
    }
    let own = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_APP_GET, &json!({}))
        .unwrap();
    assert_eq!(own["org"], PERSONAL_ID);
    assert!(own["app"].is_object());
}

fn many(count: u64) -> Vec<notchling_engine::github::manifest::Installation> {
    (0..count)
        .map(|id| notchling_engine::github::manifest::Installation {
            id: 1000 + id,
            account: format!("account-with-a-long-name-{id}"),
            account_kind: None,
            all_repos: false,
            permissions: json!({"metadata": "read"}),
            suspended: false,
        })
        .collect()
}

#[test]
fn a_five_hundred_installation_grants_reply_pages_and_every_page_fits() {
    let r = rig("gh-grants-big");
    linked(&r);
    notchling_engine::github::installs::refresh(
        &r.ops.data_dir,
        PERSONAL_ID,
        &many(500),
        &notchling_engine::github::needs::ALL,
        1,
    )
    .unwrap();
    let mut cursor = 0;
    let mut seen = 0;
    loop {
        let reply = r
            .ops
            .call(
                &caller(Tier::Agent),
                ops::GITHUB_GRANTS,
                &json!({"cursor": cursor}),
            )
            .unwrap();
        assert!(reply.to_string().len() < 512 * 1024);
        assert_eq!(reply["total"], 500);
        seen += reply["features"][0]["installations"]
            .as_array()
            .unwrap()
            .len();
        match reply["next"].as_u64() {
            Some(next) => cursor = next,
            None => break,
        }
    }
    assert_eq!(seen, 500);
    let all = r
        .ops
        .call(
            &caller(Tier::Agent),
            ops::GITHUB_GRANTS,
            &json!({"limit": 1000}),
        )
        .unwrap();
    assert!(
        all["features"][0]["installations"]
            .as_array()
            .unwrap()
            .len()
            <= 100
    );
    assert!(all.to_string().len() < 1 << 20);
}
