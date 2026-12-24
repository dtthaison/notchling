use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::cited::Cited;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::switches::Switches;
use notchling_engine::providers::http_stream::{StreamRequest, StreamResponse};
use notchling_engine::vault::list::VaultIndex;
use notchling_engine::vault::{KeychainError, VaultKeychain, VaultStore};
use notchling_events::MemorySink;

const KEY: &str = "fake-endpoint-key-0001";

#[derive(Clone, Default)]
struct FakeItem {
    data: Arc<Mutex<Option<Vec<u8>>>>,
}

impl VaultKeychain for FakeItem {
    fn read(&self) -> Result<Option<Vec<u8>>, KeychainError> {
        Ok(self.data.lock().unwrap().clone())
    }
    fn write(&self, data: &[u8]) -> Result<(), KeychainError> {
        *self.data.lock().unwrap() = Some(data.to_vec());
        Ok(())
    }
}

type Seen = Vec<(String, Vec<(String, String)>)>;

#[derive(Default)]
struct FakeHttp {
    seen: Mutex<Seen>,
    served: Mutex<Option<(Vec<&'static str>, u16)>>,
}

impl FakeHttp {
    fn answer(&self, request: &StreamRequest) -> Option<StreamResponse> {
        let served = self.served.lock().unwrap();
        let (listed, code) = served.as_ref()?;
        let (status, text) = if request.url.ends_with("/models") {
            let rows: Vec<Value> = listed.iter().map(|m| json!({"id": m})).collect();
            (200, json!({"data": rows}).to_string())
        } else if request.url.ends_with("/chat/completions") {
            let answer = json!({"choices": [{"index": 0, "finish_reason": "stop",
                "delta": {"role": "assistant", "content": "pong"}}]});
            match code {
                200 => (200, format!("data: {answer}\n\ndata: [DONE]\n\n")),
                201 => (200, json!({"error": {"message": "wrong page"}}).to_string()),
                code => (*code, json!({"error": {"message": "said no"}}).to_string()),
            }
        } else {
            (404, String::new())
        };
        Some(StreamResponse {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            body: Box::new(std::io::Cursor::new(text.into_bytes())),
        })
    }
}

impl HttpStream for FakeHttp {
    fn open(
        &self,
        request: &StreamRequest,
        _cancel: Arc<AtomicBool>,
    ) -> Result<StreamResponse, String> {
        self.seen
            .lock()
            .unwrap()
            .push((request.url.clone(), request.headers.clone()));
        if let Some(answer) = self.answer(request) {
            return Ok(answer);
        }
        let echo = request
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        Err(format!("connection refused ({echo})"))
    }
}

struct Rig {
    consent: Arc<ConsentOps>,
    vault: Arc<VaultOps>,
    endpoints: Arc<Endpoints>,
    http: Arc<FakeHttp>,
    _tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str, vault_on: bool) -> Rig {
    let tmp = TempDir::new(&format!("agent-endpoints-{tag}"));
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).unwrap();
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let cards = consent(room.clone(), inbox, Arc::new(MemorySink::new()));
    let switches = Switches::off();
    switches.vault.set(vault_on);
    let store = VaultStore::new(VaultIndex::in_data(&data), Box::new(FakeItem::default()));
    let vault = Arc::new(VaultOps::new(switches.vault.clone(), store, room));
    let http = Arc::new(FakeHttp::default());
    let endpoints = Endpoints::with_retry(
        cards.clone(),
        vault.clone(),
        data,
        http.clone(),
        Some(Vec::new()),
    );
    Rig {
        consent: cards,
        vault,
        endpoints,
        http,
        _tmp: tmp,
    }
}

impl Rig {
    fn call(&self, caller: &Caller, op: &str, args: Value) -> Result<Value, ApiError> {
        self.endpoints.call(caller, op, &args)
    }

    fn save(&self, args: Value) -> Result<Value, ApiError> {
        self.call(&app_caller(), ops::AGENT_ENDPOINT_SAVE, args)
    }

    fn seed_entry(&self, name: &str, ask: bool) {
        let entry = json!({"name": name, "kind": "token",
            "url": "https://openrouter.ai/api/v1", "ask": ask});
        self.vault
            .call(
                &app_caller(),
                ops::VAULT_SAVE,
                &json!({"entry": entry, "value": {"secret": KEY}}),
            )
            .unwrap();
    }

    fn entry(&self, name: &str) -> Option<VaultEntry> {
        self.vault.store().entry(name).unwrap()
    }

    fn rows(&self) -> Vec<Saved> {
        Registry::load(&self.endpoints.file).unwrap().endpoints
    }

    fn card(&self, args: Value) -> String {
        let reply = self
            .call(&agent_caller(), ops::AGENT_ENDPOINT_REQUEST, args)
            .unwrap();
        assert_eq!(reply["state"], "waiting", "{reply}");
        reply["request"]["id"].as_str().unwrap().to_string()
    }

    fn apply(&self, id: &str) -> Result<Value, ApiError> {
        let row = self.consent.get_row(id).unwrap();
        let op = row.change["apply"]["op"].as_str().unwrap().to_string();
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        let me = self.endpoints.clone();
        let run_op = op.clone();
        Cited::apply(&*self.endpoints, &app_caller(), &op, &args, &move |given| {
            me.call(&app_caller(), &run_op, given)
        })
    }
}

#[test]
fn the_ops_have_the_right_tiers_and_only_a_card_claims_save_and_remove() {
    let r = rig("tiers", true);
    let spec = |op| r.endpoints.spec(op);
    assert_eq!(spec(ops::AGENT_ENDPOINTS), Some(OpSpec::AGENT_READ));
    assert_eq!(spec(ops::AGENT_ENDPOINT_TEST), Some(OpSpec::AGENT_ACTS));
    assert_eq!(spec(ops::AGENT_ENDPOINT_REQUEST), Some(OpSpec::AGENT_ACTS));
    assert_eq!(spec(ops::AGENT_ENDPOINT_SAVE), Some(OpSpec::APP));
    assert_eq!(spec(ops::AGENT_ENDPOINT_REMOVE), Some(OpSpec::APP));
    assert_eq!(spec(ops::EMBED_REQUEST), None);
    let cited: &dyn Cited = &*r.endpoints;
    assert!(cited.claims(ops::AGENT_ENDPOINT_SAVE, &json!({"consentId": "c1"})));
    assert!(cited.claims(ops::AGENT_ENDPOINT_REMOVE, &json!({"consentId": "c1"})));
    assert!(!cited.claims(ops::AGENT_ENDPOINT_SAVE, &json!({"name": "x"})));
    assert!(!cited.claims(ops::AGENT_ENDPOINT_REQUEST, &json!({"consentId": "c1"})));
}

#[test]
fn saving_with_a_key_makes_an_owned_vault_entry_and_a_row_without_the_key() {
    let r = rig("key", true);
    let reply = r
        .save(json!({"name": "Work", "preset": "openrouter", "key": KEY}))
        .unwrap();
    assert_eq!(reply["saved"], true);
    assert_eq!(reply["created"], true);
    assert_eq!(reply["endpoint"]["name"], "work");
    assert_eq!(reply["endpoint"]["entry"], "agent-work");
    assert_eq!(reply["endpoint"]["owned"], true);
    assert_eq!(reply["endpoint"]["host"], "openrouter.ai");
    assert_eq!(reply["endpoint"]["keyless"], false);
    assert_eq!(reply["probe"]["reachable"], false);
    assert!(!reply.to_string().contains(KEY), "{reply}");
    let entry = r.entry("agent-work").unwrap();
    assert_eq!(entry.url.as_deref(), Some("https://openrouter.ai/api/v1"));
    let value = r.vault.store().value(&entry).unwrap().unwrap();
    assert_eq!(value.secret, KEY);
    let file = std::fs::read_to_string(&r.endpoints.file).unwrap();
    assert!(!file.contains(KEY), "{file}");
    let rows = r.rows();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].owned);
}

#[test]
fn the_key_goes_only_to_the_endpoint_host_and_never_into_the_probe_text() {
    let r = rig("host", true);
    let reply = r
        .save(json!({"name": "work", "preset": "openrouter", "key": KEY}))
        .unwrap();
    let seen = r.http.seen.lock().unwrap();
    assert!(!seen.is_empty());
    for (url, headers) in seen.iter() {
        assert!(url.starts_with("https://openrouter.ai/"), "{url}");
        assert!(headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("authorization") && v.contains(KEY)));
    }
    let shown = reply.to_string();
    assert!(!shown.contains(KEY), "{shown}");
    let file = std::fs::read_to_string(&r.endpoints.file).unwrap();
    assert!(!file.contains(KEY), "{file}");
}

#[test]
fn a_key_is_refused_while_the_vault_is_off_and_nothing_is_saved() {
    let r = rig("off", false);
    let e = r
        .save(json!({"name": "work", "preset": "openrouter", "key": KEY}))
        .unwrap_err();
    assert!(!e.message.contains(KEY));
    assert!(r.rows().is_empty());
    assert!(r.entry("agent-work").is_none());
}

#[test]
fn a_key_over_plain_http_to_a_public_host_is_refused_before_anything_is_stored() {
    let r = rig("plain", true);
    let e = r
        .save(json!({"name": "work", "url": "http://example.com/v1", "key": KEY}))
        .unwrap_err();
    assert!(e.message.contains("Plain http"), "{}", e.message);
    assert!(!e.message.contains(KEY));
    assert!(r.rows().is_empty());
    assert!(r.entry("agent-work").is_none());
}

#[test]
fn a_key_and_a_vault_entry_together_are_refused() {
    let r = rig("both", true);
    r.seed_entry("or", false);
    let e = r
        .save(json!({"name": "work", "preset": "openrouter", "key": KEY, "vaultEntry": "or"}))
        .unwrap_err();
    assert!(e.message.contains("not both"), "{}", e.message);
}

#[test]
fn a_keyless_local_preset_saves_without_a_vault_entry() {
    let r = rig("local", false);
    let reply = r
        .save(json!({"name": "ollama", "preset": "ollama"}))
        .unwrap();
    assert_eq!(reply["endpoint"]["keyless"], true);
    assert_eq!(reply["endpoint"]["url"], "http://localhost:11434/v1");
    assert!(reply["endpoint"]["entry"].is_null());
    assert!(r.http.seen.lock().unwrap().iter().all(|(_, h)| h
        .iter()
        .all(|(k, _)| !k.eq_ignore_ascii_case("authorization"))));
}

#[test]
fn an_existing_vault_entry_is_referenced_not_owned() {
    let r = rig("ref", true);
    r.seed_entry("or", false);
    let reply = r
        .save(json!({"name": "work", "preset": "openrouter", "vaultEntry": "OR"}))
        .unwrap();
    assert_eq!(reply["endpoint"]["entry"], "or");
    assert_eq!(reply["endpoint"]["owned"], false);
    assert!(!reply.to_string().contains(KEY));
    let seen = r.http.seen.lock().unwrap();
    assert!(seen
        .iter()
        .any(|(_, h)| h.iter().any(|(_, v)| v.contains(KEY))));
}

#[test]
fn a_missing_vault_entry_is_refused() {
    let r = rig("missing", true);
    let e = r
        .save(json!({"name": "work", "preset": "openrouter", "vaultEntry": "nope"}))
        .unwrap_err();
    assert!(e.message.contains("nope"), "{}", e.message);
    assert!(r.rows().is_empty());
}

#[test]
fn an_entry_that_asks_first_is_not_read_for_a_test() {
    let r = rig("asks", true);
    r.seed_entry("or", true);
    r.save(json!({"name": "work", "preset": "openrouter", "vaultEntry": "or", "probe": false}))
        .unwrap();
    let reply = r
        .call(
            &agent_caller(),
            ops::AGENT_ENDPOINT_TEST,
            json!({"name": "work"}),
        )
        .unwrap();
    assert_eq!(reply["probe"]["ok"], false);
    assert!(reply["probe"]["error"]
        .as_str()
        .unwrap()
        .contains("asks before each use"));
    assert!(r.http.seen.lock().unwrap().is_empty());
}

#[test]
fn a_test_stores_the_probe_and_reports_an_unreachable_host() {
    let r = rig("test", true);
    r.save(json!({"name": "ollama", "preset": "ollama", "probe": false}))
        .unwrap();
    assert!(r.rows()[0].probe.is_none());
    let reply = r
        .call(
            &agent_caller(),
            ops::AGENT_ENDPOINT_TEST,
            json!({"name": "ollama"}),
        )
        .unwrap();
    assert_eq!(reply["probe"]["reachable"], false);
    assert!(reply["probe"]["error"].is_string());
    let stored = r.rows()[0].probe.clone().unwrap();
    assert!(!stored.ok);
    assert!(r
        .call(
            &agent_caller(),
            ops::AGENT_ENDPOINT_TEST,
            json!({"name": "ghost"})
        )
        .is_err());
}

#[test]
fn the_list_shows_hosts_and_entries_but_no_key() {
    let r = rig("list", true);
    r.save(json!({"name": "work", "preset": "openrouter", "key": KEY}))
        .unwrap();
    r.save(json!({"name": "ollama", "preset": "ollama", "probe": false}))
        .unwrap();
    let reply = r
        .call(&agent_caller(), ops::AGENT_ENDPOINTS, json!({}))
        .unwrap();
    let rows = reply["endpoints"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["name"], "ollama");
    assert_eq!(rows[1]["entry"], "agent-work");
    assert!(!reply.to_string().contains(KEY));
}

#[test]
fn an_update_keeps_the_key_and_follows_a_new_url_into_the_owned_entry() {
    let r = rig("update", true);
    r.save(json!({"name": "work", "preset": "openrouter", "key": KEY, "probe": false}))
        .unwrap();
    let reply = r
        .save(json!({"name": "work", "url": "https://proxy.example.com/v1", "probe": false}))
        .unwrap();
    assert_eq!(reply["created"], false);
    assert_eq!(reply["endpoint"]["entry"], "agent-work");
    assert_eq!(reply["endpoint"]["url"], "https://proxy.example.com/v1");
    let entry = r.entry("agent-work").unwrap();
    assert_eq!(entry.url.as_deref(), Some("https://proxy.example.com/v1"));
    let value = r.vault.store().value(&entry).unwrap().unwrap();
    assert_eq!(value.secret, KEY);
}

#[test]
fn a_new_key_replaces_the_owned_entrys_value() {
    let r = rig("rekey", true);
    r.save(json!({"name": "work", "preset": "openrouter", "key": KEY, "probe": false}))
        .unwrap();
    r.save(json!({"name": "work", "key": "fake-endpoint-key-0002", "probe": false}))
        .unwrap();
    let entry = r.entry("agent-work").unwrap();
    let value = r.vault.store().value(&entry).unwrap().unwrap();
    assert_eq!(value.secret, "fake-endpoint-key-0002");
    assert_eq!(r.rows().len(), 1);
}

#[test]
fn a_key_never_takes_over_a_vault_entry_that_is_not_ours() {
    let r = rig("clash", true);
    r.seed_entry("agent-work", false);
    let e = r
        .save(json!({"name": "work", "preset": "openrouter", "key": "fake-endpoint-key-0002"}))
        .unwrap_err();
    assert!(e.message.contains("already has an entry"), "{}", e.message);
    let entry = r.entry("agent-work").unwrap();
    assert_eq!(r.vault.store().value(&entry).unwrap().unwrap().secret, KEY);
}

#[test]
fn removing_drops_an_owned_entry_and_keeps_a_referenced_one() {
    let r = rig("remove", true);
    r.seed_entry("or", false);
    r.save(json!({"name": "mine", "preset": "openrouter", "key": KEY, "probe": false}))
        .unwrap();
    r.save(json!({"name": "shared", "preset": "openrouter", "vaultEntry": "or", "probe": false}))
        .unwrap();
    let gone = r
        .call(
            &app_caller(),
            ops::AGENT_ENDPOINT_REMOVE,
            json!({"name": "mine"}),
        )
        .unwrap();
    assert_eq!(gone["entryRemoved"], true);
    assert!(r.entry("agent-mine").is_none());
    let kept = r
        .call(
            &app_caller(),
            ops::AGENT_ENDPOINT_REMOVE,
            json!({"name": "shared"}),
        )
        .unwrap();
    assert_eq!(kept["entryRemoved"], false);
    assert!(r.entry("or").is_some());
    assert!(r.rows().is_empty());
    assert!(r
        .call(
            &app_caller(),
            ops::AGENT_ENDPOINT_REMOVE,
            json!({"name": "mine"})
        )
        .is_err());
}

#[test]
fn a_damaged_list_is_reported_and_never_overwritten() {
    let r = rig("damaged", true);
    std::fs::write(&r.endpoints.file, "{not json").unwrap();
    let e = r
        .save(json!({"name": "work", "preset": "ollama"}))
        .unwrap_err();
    assert!(e.message.contains("damaged"), "{}", e.message);
    assert_eq!(
        std::fs::read_to_string(&r.endpoints.file).unwrap(),
        "{not json"
    );
}

#[test]
fn an_agent_request_opens_a_card_that_carries_no_key() {
    let r = rig("card", true);
    r.seed_entry("or", false);
    let id = r.card(
        json!({"action": "add", "name": "work", "preset": "openrouter",
        "vaultEntry": "or", "reason": "to try a cheaper model"}),
    );
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, ENDPOINT);
    assert_eq!(row.target, "work");
    assert_eq!(row.change["action"], "add");
    assert_eq!(row.change["apply"]["op"], ops::AGENT_ENDPOINT_SAVE);
    assert_eq!(
        row.change["apply"]["args"],
        json!({"name": "work", "preset": "openrouter",
            "url": "https://openrouter.ai/api/v1", "vaultEntry": "or"})
    );
    assert_eq!(row.facts[0]["line"], "consent-endpoint-add");
    assert!(!serde_json::to_string(&row.change).unwrap().contains(KEY));
    assert!(r.rows().is_empty());
}

#[test]
fn a_request_refuses_a_secret_in_any_field() {
    let r = rig("secret", true);
    for field in [
        "apiKey", "api_key", "secret", "token", "password", "value", "key",
    ] {
        let mut args = json!({"action": "add", "name": "work", "preset": "openrouter"});
        args[field] = json!(KEY);
        let e = r
            .call(&agent_caller(), ops::AGENT_ENDPOINT_REQUEST, args)
            .unwrap_err();
        assert!(e.message.contains("never carries an API key"), "{field}");
        assert!(!e.message.contains(KEY));
    }
}

#[test]
fn a_request_checks_the_endpoint_exists_or_not() {
    let r = rig("exists", true);
    r.save(json!({"name": "ollama", "preset": "ollama", "probe": false}))
        .unwrap();
    let ask = |args: Value| r.call(&agent_caller(), ops::AGENT_ENDPOINT_REQUEST, args);
    assert!(ask(json!({"action": "add", "name": "ollama", "preset": "ollama"})).is_err());
    assert!(
        ask(json!({"action": "update", "name": "ghost", "url": "https://x.example/v1"})).is_err()
    );
    assert!(ask(json!({"action": "remove", "name": "ghost"})).is_err());
    assert!(ask(json!({"action": "update", "name": "ollama"})).is_err());
    assert!(ask(json!({"action": "add", "name": "x"})).is_err());
    assert!(ask(json!({"action": "add", "name": "x", "preset": "nope"})).is_err());
    assert!(ask(json!({"action": "rename", "name": "x"})).is_err());
    assert!(ask(json!({"action": "add", "name": "local", "preset": "ollama"})).is_err());
    assert!(ask(
        json!({"action": "add", "name": "x", "preset": "openrouter", "vaultEntry": "nope"})
    )
    .is_err());
    assert!(ask(json!({"action": "add", "name": "x", "url": "http://example.com/v1"})).is_err());
    assert!(ask(json!({"action": "add", "name": "y", "url": "https://example.com/v1"})).is_ok());
}

#[test]
fn a_dry_run_opens_no_card() {
    let r = rig("dry", true);
    let reply = r
        .call(
            &agent_caller(),
            ops::AGENT_ENDPOINT_REQUEST,
            json!({"action": "add", "name": "ollama", "preset": "ollama", "dryRun": true}),
        )
        .unwrap();
    assert_eq!(reply["dryRun"], true);
    assert_eq!(reply["would"], "ask");
    assert!(reply["request"]["id"].is_null(), "{reply}");
}

#[test]
fn a_yes_applies_an_add_once() {
    let r = rig("yes", true);
    let id = r.card(json!({"action": "add", "name": "ollama", "preset": "ollama"}));
    let reply = r.apply(&id).unwrap();
    assert_eq!(reply["saved"], true);
    assert_eq!(r.rows().len(), 1);
    assert_eq!(r.rows()[0].url, "http://localhost:11434/v1");
    assert!(r.apply(&id).is_err());
    assert_eq!(r.rows().len(), 1);
}

#[test]
fn a_yes_to_a_remove_drops_the_row() {
    let r = rig("yes-remove", true);
    r.save(json!({"name": "ollama", "preset": "ollama", "probe": false}))
        .unwrap();
    let id = r.card(json!({"action": "remove", "name": "ollama"}));
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.facts[0]["line"], "consent-endpoint-remove");
    assert_eq!(row.change["apply"]["op"], ops::AGENT_ENDPOINT_REMOVE);
    r.apply(&id).unwrap();
    assert!(r.rows().is_empty());
}

#[test]
fn a_card_for_something_else_is_refused() {
    let r = rig("else", true);
    let id = r.card(json!({"action": "add", "name": "ollama", "preset": "ollama"}));
    let args = json!({"name": "ollama", "preset": "custom",
        "url": "http://localhost:9/v1", "consentId": id});
    let e = Cited::apply(
        &*r.endpoints,
        &app_caller(),
        ops::AGENT_ENDPOINT_SAVE,
        &args,
        &|_| Ok(json!({})),
    )
    .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert!(e.message.contains("something else"), "{}", e.message);
    assert!(r.rows().is_empty());
}

#[test]
fn a_card_cannot_carry_a_key_in_its_apply_args() {
    let r = rig("cardkey", true);
    let id = r.card(json!({"action": "add", "name": "ollama", "preset": "ollama"}));
    let args = json!({"name": "ollama", "preset": "ollama",
        "url": "http://localhost:11434/v1", "key": KEY, "consentId": id});
    let e = Cited::apply(
        &*r.endpoints,
        &app_caller(),
        ops::AGENT_ENDPOINT_SAVE,
        &args,
        &|_| Ok(json!({})),
    )
    .unwrap_err();
    assert!(!e.message.contains(KEY));
    assert!(r.rows().is_empty());
}

#[test]
fn a_card_whose_endpoint_appeared_meanwhile_is_stale() {
    let r = rig("stale", true);
    let id = r.card(json!({"action": "add", "name": "ollama", "preset": "ollama"}));
    r.save(json!({"name": "ollama", "preset": "ollama", "probe": false}))
        .unwrap();
    let e = r.apply(&id).unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert!(e.message.contains("no longer fits"), "{}", e.message);
    assert_eq!(r.rows().len(), 1);
}

#[test]
fn a_card_whose_vault_entry_vanished_is_stale() {
    let r = rig("vanish", true);
    r.seed_entry("or", false);
    let id = r.card(
        json!({"action": "add", "name": "work", "preset": "openrouter",
        "vaultEntry": "or"}),
    );
    r.vault
        .call(&app_caller(), ops::VAULT_REMOVE, &json!({"name": "or"}))
        .unwrap();
    let e = r.apply(&id).unwrap_err();
    assert!(e.message.contains("no longer fits"), "{}", e.message);
    assert!(r.rows().is_empty());
}

#[test]
fn only_the_app_may_apply_a_card() {
    let r = rig("agent-applies", true);
    let id = r.card(json!({"action": "add", "name": "ollama", "preset": "ollama"}));
    let row = r.consent.get_row(&id).unwrap();
    let mut args = row.change["apply"]["args"].clone();
    args["consentId"] = json!(id);
    let e = Cited::apply(
        &*r.endpoints,
        &agent_caller(),
        ops::AGENT_ENDPOINT_SAVE,
        &args,
        &|_| Ok(json!({})),
    )
    .unwrap_err();
    assert!(!e.message.is_empty());
    assert!(r.rows().is_empty());
}

#[test]
fn the_same_idempotency_key_returns_the_same_card_and_a_changed_one_is_refused() {
    let r = rig("idem", true);
    let args = json!({"action": "add", "name": "ollama", "preset": "ollama",
        "consent": {"key": "k-1"}});
    let first = r
        .call(&agent_caller(), ops::AGENT_ENDPOINT_REQUEST, args.clone())
        .unwrap();
    let again = r
        .call(&agent_caller(), ops::AGENT_ENDPOINT_REQUEST, args)
        .unwrap();
    assert_eq!(first["request"]["id"], again["request"]["id"]);
    let other = json!({"action": "add", "name": "ollama", "preset": "custom",
        "url": "http://localhost:9/v1", "consent": {"key": "k-1"}});
    let e = r
        .call(&agent_caller(), ops::AGENT_ENDPOINT_REQUEST, other)
        .unwrap_err();
    assert!(e.message.contains("different request"), "{}", e.message);
}

#[test]
fn a_key_saved_again_after_its_owned_entry_was_deleted_makes_a_new_entry() {
    let r = rig("redo", true);
    r.save(json!({"name": "work", "preset": "openrouter", "key": KEY, "probe": false}))
        .unwrap();
    r.vault
        .call(
            &app_caller(),
            ops::VAULT_REMOVE,
            &json!({"name": "agent-work"}),
        )
        .unwrap();
    r.save(json!({"name": "work", "key": "fake-endpoint-key-0002", "probe": false}))
        .unwrap();
    let entry = r.entry("agent-work").unwrap();
    let value = r.vault.store().value(&entry).unwrap().unwrap();
    assert_eq!(value.secret, "fake-endpoint-key-0002");
}

#[test]
fn an_update_card_whose_endpoint_changed_meanwhile_is_stale() {
    let r = rig("drift", true);
    r.seed_entry("prod", false);
    r.save(json!({"name": "work", "preset": "openrouter", "key": KEY, "probe": false}))
        .unwrap();
    let id = r.card(json!({"action": "update", "name": "work", "url": "https://proxy.example/v1"}));
    r.save(json!({"name": "work", "vaultEntry": "prod", "probe": false}))
        .unwrap();
    let e = r.apply(&id).unwrap_err();
    assert!(e.message.contains("no longer fits"), "{}", e.message);
    assert_eq!(r.rows()[0].entry.as_deref(), Some("prod"));
}

#[test]
fn removing_an_owned_endpoint_while_the_vault_is_off_changes_nothing() {
    let r = rig("off-remove", false);
    let mut row = Saved::new("work", "custom", "https://gpu.example/v1");
    row.entry = Some("agent-work".into());
    row.owned = true;
    let mut registry = Registry::default();
    registry.upsert(row);
    registry.save(&r.endpoints.file).unwrap();
    assert!(r
        .call(
            &app_caller(),
            ops::AGENT_ENDPOINT_REMOVE,
            json!({"name": "work"})
        )
        .is_err());
    assert_eq!(r.rows().len(), 1);
}

#[test]
fn naming_a_vault_entry_while_the_vault_is_off_is_refused() {
    let r = rig("off-name", false);
    let e = r
        .call(
            &agent_caller(),
            ops::AGENT_ENDPOINT_REQUEST,
            json!({"action": "add", "name": "work", "preset": "openrouter", "vaultEntry": "or"}),
        )
        .unwrap_err();
    assert!(
        !e.message.contains("There is no Vault entry"),
        "{}",
        e.message
    );
}

#[test]
fn a_model_tested_by_name_stays_in_the_list_and_goes_with_a_new_url() {
    let r = rig("named", true);
    r.save(json!({"name": "work", "url": "https://gpu.example/v1", "probe": false}))
        .unwrap();
    let test = |model: Option<&str>, code: u16| {
        *r.http.served.lock().unwrap() = Some((vec!["big", "small"], code));
        r.call(
            &agent_caller(),
            ops::AGENT_ENDPOINT_TEST,
            json!({"name": "work", "model": model}),
        )
        .unwrap()
    };
    let reply = test(Some("free"), 429);
    assert_eq!(reply["probe"]["ok"], false, "{reply}");
    assert_eq!(reply["models"], json!(["big", "small"]));
    assert_eq!(reply["endpoint"]["models"], json!(["free", "big", "small"]));
    let list = || {
        r.call(&agent_caller(), ops::AGENT_ENDPOINTS, json!({}))
            .unwrap()["endpoints"][0]["models"]
            .clone()
    };
    test(None, 200);
    assert_eq!(list(), json!(["free", "big", "small"]));
    let kept = r
        .save(json!({"name": "work", "url": "https://gpu.example/v1", "probe": false}))
        .unwrap();
    assert_eq!(kept["models"], json!(["free", "big", "small"]));

    test(Some("free"), 404);
    assert_eq!(list(), json!(["big", "small"]));

    test(Some("free"), 200);
    assert_eq!(list(), json!(["free", "big", "small"]));
    let old = r.endpoints.load().unwrap().get("work").cloned().unwrap();
    r.save(json!({"name": "work", "url": "https://other.example/v1", "probe": false}))
        .unwrap();
    assert_eq!(list(), json!(["big", "small"]));

    let late = r.endpoints.run_test(&old, None, Some("free"));
    assert!(late.probe.ok);
    r.endpoints.record(&old, &late).unwrap();
    assert_eq!(list(), json!(["big", "small"]));

    assert_eq!(test(Some("typo"), 201)["probe"]["ok"], false);
    assert_eq!(list(), json!(["big", "small"]));
}

#[test]
fn a_model_name_no_session_could_take_is_refused_unasked() {
    let r = rig("bad-name", true);
    r.save(json!({"name": "work", "url": "https://gpu.example/v1", "probe": false}))
        .unwrap();
    for name in ["two words", "bell\u{7}", &"m".repeat(121)] {
        let args = json!({"name": "work", "model": name});
        let refused = r
            .call(&agent_caller(), ops::AGENT_ENDPOINT_TEST, args)
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::BadRequest, "{name}");
    }
    assert!(r.http.seen.lock().unwrap().is_empty());
}
