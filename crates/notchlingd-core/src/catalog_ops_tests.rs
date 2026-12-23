use crate::accounts_ops_tests::{profile, world, World, ID1, ID2};
use crate::acting_ops_tests::{app, FakeRoom};
use crate::catalog_ops::{CatalogService, Spawner};
use crate::limits_ops_tests::{TempDir, NOW};
use crate::op_group::OpGroup;
use notchling_engine::accounts::claude::{LIVE_SERVICE, SAVED_SERVICE};
use notchling_engine::accounts::fake::{MemoryKeychain, PanicHttp, PanicKeychain, ScriptedHttp};
use notchling_engine::accounts::http::{PROFILE_URL, TOKEN_URL};
use notchling_engine::catalog::claude_live::MODELS_URL;
use notchling_engine::catalog::live_cache::LiveCache;
use notchling_engine::catalog::{Catalog, LiveModel, Tool};
use notchling_engine::tools::agy::ConfigOption;
use notchling_local_api::{ops, ErrorCode, OpSpec};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const MODELS_LIST: &str = include_str!("../../engine/tests/fixtures/catalog/models-list.json");
const CODEX_CACHE: &str = r#"{"models":[
  {"slug":"gpt-test","display_name":"GPT Test","visibility":"list","priority":1,
   "context_window":272000,"default_reasoning_level":"high",
   "supported_reasoning_levels":[{"effort":"low"},{"effort":"high"}]}]}"#;

type Job = Box<dyn FnOnce() + Send>;

#[derive(Clone, Default)]
struct Jobs(Arc<Mutex<Vec<Job>>>);

impl Jobs {
    fn spawner(&self) -> Spawner {
        let jobs = self.0.clone();
        Arc::new(move |job| jobs.lock().unwrap().push(job))
    }

    fn waiting(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    fn run(&self) {
        let jobs: Vec<Job> = std::mem::take(&mut *self.0.lock().unwrap());
        for job in jobs {
            job();
        }
    }
}

struct Rig {
    tmp: TempDir,
    world: World,
    chain: Arc<MemoryKeychain>,
    http: Arc<ScriptedHttp>,
    pub room: Arc<FakeRoom>,
    jobs: Jobs,
    service: Arc<CatalogService>,
    pub clock: Arc<Mutex<f64>>,
    logs: Arc<Mutex<Vec<String>>>,
}

fn live_login(expires_at: Option<u64>) -> String {
    let expiry = expires_at.map_or(String::new(), |ms| format!(r#","expiresAt":{ms}"#));
    format!(r#"{{"claudeAiOauth":{{"accessToken":"test-access-1"{expiry}}}}}"#)
}

fn rig(tag: &str, on: bool, login: &str) -> Rig {
    let chain = Arc::new(MemoryKeychain::new());
    let http = Arc::new(ScriptedHttp::new());
    let world = world(tag, on, chain.clone(), http.clone());
    std::fs::write(
        world.d.0.join("home/.claude.json"),
        "{\"oauthAccount\": {\"accountUuid\": \"a1a1\", \"organizationUuid\": \"0101\", \"emailAddress\": \"one@example.com\"}}",
    )
    .unwrap();
    chain.put(LIVE_SERVICE, "me", login);
    http.answer(PROFILE_URL, 200, &profile(ID1, "one@example.com"));
    if on {
        world.ops.store().sync().expect("the fake login is read");
    }
    let tmp = TempDir::new("catalog-ops");
    tmp.write("codex/models_cache.json", CODEX_CACHE);
    let room = Arc::new(FakeRoom::default());
    let jobs = Jobs::default();
    let store = world.ops.store();
    let clock = Arc::new(Mutex::new(NOW));
    let logs = Arc::new(Mutex::new(Vec::new()));
    let (now, log) = (clock.clone(), logs.clone());
    let service = Arc::new(
        CatalogService::new(
            Catalog::built_in(),
            LiveCache::new(tmp.path("state/live-models.json")),
            tmp.path("codex"),
            Some((store.clone(), world.flag.clone())),
            store.env().http.clone(),
        )
        .with_room(room.clone())
        .with_clock(Arc::new(move || *now.lock().unwrap()))
        .with_spawner(jobs.spawner())
        .with_claude_code_config(tmp.path("claude-code/.claude.json"))
        .with_log(Box::new(move |line| {
            log.lock().unwrap().push(line.to_string())
        })),
    );
    Rig {
        tmp,
        world,
        chain,
        http,
        room,
        jobs,
        service,
        clock,
        logs,
    }
}

pub fn seeded(
    tag: &str,
    live: &[LiveModel],
    overrides: Option<&str>,
) -> (TempDir, Arc<CatalogService>) {
    let tmp = TempDir::new(tag);
    if let Some(text) = overrides {
        tmp.write("state/catalog.json", text);
    }
    let cache = LiveCache::new(tmp.path("state/live-models.json"));
    if !live.is_empty() {
        cache.put(Tool::Claude, NOW, live);
    }
    let service = Arc::new(CatalogService::new(
        Catalog::load(&tmp.path("state/catalog.json")),
        cache,
        tmp.path("codex"),
        None,
        Arc::new(PanicHttp),
    ));
    (tmp, service)
}

impl Rig {
    fn get(&self, tool: &str) -> Result<Value, notchling_local_api::ApiError> {
        self.service
            .call(&app(), ops::CATALOG_GET, &json!({"tool": tool}))
    }

    fn model_requests(&self) -> Vec<(String, Option<String>)> {
        self.http
            .seen()
            .into_iter()
            .filter(|(url, _)| url.starts_with("https://api.anthropic.com/v1/models"))
            .collect()
    }

    fn cache(&self) -> LiveCache {
        LiveCache::new(self.tmp.path("state/live-models.json"))
    }
}

fn ids(reply: &Value) -> Vec<String> {
    reply["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn catalog_get_is_agent_tier_and_read_only() {
    let r = rig("spec", false, &live_login(None));
    assert_eq!(r.service.spec(ops::CATALOG_GET), Some(OpSpec::AGENT_READ));
    assert_eq!(r.service.spec("catalog.set"), None);
    assert!(r.service.topics().contains(&"tools"));
}

#[test]
fn catalog_get_answers_each_tool_from_its_source() {
    let r = rig("sources", true, &live_login(None));
    r.cache().put(
        Tool::Claude,
        NOW - 100.0,
        &[LiveModel {
            id: "claude-fable-5-3".into(),
            name: Some("Claude Fable 5.3".into()),
            ..LiveModel::default()
        }],
    );
    let claude = r.get("claude").unwrap();
    assert_eq!(claude["tool"], "claude");
    assert_eq!(claude["fetchedAt"], NOW - 100.0);
    let fable = claude["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "claude-fable-5-3")
        .expect("the live model is listed");
    assert_eq!(fable["borrowed"], true, "newer than the data file's Fable");
    assert!(r.model_requests().is_empty());

    let codex = r.get("codex").unwrap();
    assert_eq!(ids(&codex), ["gpt-test"]);
    let model = &codex["models"][0];
    assert_eq!(model["name"], "GPT Test");
    assert_eq!(model["contextWindow"], 272_000);
    assert_eq!(model["efforts"], json!(["low", "high"]));
    assert_eq!(model["defaultEffort"], "high");
    assert!(
        codex["fetchedAt"].as_f64().is_some(),
        "the cache file's mtime"
    );

    let agy = r.get("antigravity").unwrap();
    assert_eq!(agy["models"], json!([]));
    assert_eq!(agy["fetchedAt"], Value::Null);

    r.tmp.write(
        "codex/models_cache.json",
        r#"{"models":[{"slug":"gpt-other","visibility":"list"}]}"#,
    );
    assert_eq!(ids(&r.get("codex").unwrap()), ["gpt-other"]);
}

#[test]
fn an_unknown_tool_is_invalid() {
    let r = rig("unknown", false, &live_login(None));
    for args in [json!({"tool": "gemini"}), json!({}), json!({"tool": 5})] {
        let e = r.service.call(&app(), ops::CATALOG_GET, &args).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest, "{args}");
    }
}

#[test]
fn a_due_claude_list_is_fetched_once_with_the_live_token_and_never_renewed() {
    let r = rig("due", true, &live_login(None));
    r.http.answer(MODELS_URL, 200, MODELS_LIST);
    let before = r.get("claude").unwrap();
    assert_eq!(before["fetchedAt"], Value::Null);
    assert!(!ids(&before).contains(&"claude-fable-5-3".to_string()));
    assert_eq!(r.jobs.waiting(), 1);
    r.get("claude").unwrap();
    assert_eq!(r.jobs.waiting(), 1);
    assert!(r.model_requests().is_empty(), "off the caller's thread");

    r.jobs.run();
    let seen = r.model_requests();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].1.as_deref(), Some("test-access-1"));
    assert!(
        !r.http.seen().iter().any(|(url, _)| url == TOKEN_URL),
        "no token was renewed"
    );
    assert_eq!(r.cache().get(Tool::Claude).unwrap().0, NOW);
    assert_eq!(r.room.named("catalog.changed"), [json!({"tool": "claude"})]);

    let after = r.get("claude").unwrap();
    assert!(ids(&after).contains(&"claude-fable-5-3".to_string()));
    assert_eq!(after["fetchedAt"], NOW);
    assert_eq!(r.jobs.waiting(), 0);
    assert_eq!(r.model_requests().len(), 1);
}

#[test]
fn an_expired_live_login_asks_for_nothing_and_a_failed_fetch_keeps_the_old_list() {
    let r = rig("expired", true, &live_login(Some(1_000)));
    r.chain.put(
        SAVED_SERVICE,
        ID2,
        r#"{"claudeAiOauth":{"accessToken":"test-access-2","refreshToken":"test-refresh-2","expiresAt":1},
            "oauthAccount":{"accountUuid":"a2a2","organizationUuid":"0202","emailAddress":"two@example.com"}}"#,
    );
    std::fs::create_dir_all(r.world.d.0.join("data/daemon")).unwrap();
    std::fs::write(
        r.world.d.0.join("data/daemon/accounts.json"),
        format!(r#"[{{"id":"{ID2}","email":"two@example.com","plan":"Pro"}}]"#),
    )
    .unwrap();
    r.http.answer(
        TOKEN_URL,
        200,
        r#"{"access_token":"test-access-new","refresh_token":"test-refresh-new","expires_in":3600}"#,
    );
    r.get("claude").unwrap();
    r.jobs.run();
    assert!(r.model_requests().is_empty(), "no token, no request");
    assert!(
        !r.http.seen().iter().any(|(url, _)| url == TOKEN_URL),
        "nothing was renewed"
    );
    assert!(r.cache().get(Tool::Claude).is_none());

    let r = rig("failed", true, &live_login(None));
    let old = [LiveModel {
        id: "claude-opus-5-5".into(),
        ..LiveModel::default()
    }];
    r.cache().put(Tool::Claude, NOW - 200_000.0, &old);
    r.http.answer(MODELS_URL, 500, "");
    r.get("claude").unwrap();
    r.jobs.run();
    let cached = r.cache().get(Tool::Claude).unwrap();
    assert_eq!((cached.0, cached.1), (NOW - 200_000.0, old.to_vec()));
    assert!(r.room.named("catalog.changed").is_empty());
    r.get("claude").unwrap();
    assert_eq!(r.jobs.waiting(), 0);
}

#[test]
fn nothing_is_fetched_while_the_accounts_switch_is_off() {
    let r = rig("off", true, &live_login(None));
    r.http.answer(MODELS_URL, 200, MODELS_LIST);
    r.world.flag.set(false);
    let seen_before = r.http.seen().len();
    r.get("claude").unwrap();
    assert_eq!(r.jobs.waiting(), 0);
    r.jobs.run();
    assert_eq!(r.http.seen().len(), seen_before, "no request while off");
    let w = world(
        "off-panic",
        false,
        Arc::new(PanicKeychain),
        Arc::new(PanicHttp),
    );
    let tmp = TempDir::new("catalog-off");
    let store = w.ops.store();
    let service = CatalogService::new(
        Catalog::built_in(),
        LiveCache::new(tmp.path("live.json")),
        tmp.path("codex"),
        Some((store.clone(), w.flag.clone())),
        store.env().http.clone(),
    );
    service.refresh_claude();
    assert!(
        !service.models(Tool::Claude).is_empty(),
        "the data file's list"
    );
}

impl Rig {
    fn at(&self, now: f64) {
        *self.clock.lock().unwrap() = now;
    }

    fn try_claude(&self) {
        self.get("claude").unwrap();
        self.jobs.run();
    }
}

#[test]
fn a_failed_fetch_is_logged_once_by_its_status_alone() {
    let r = rig("logged", true, &live_login(None));
    r.http
        .answer(MODELS_URL, 401, r#"{"error": "test-access-1 leaked"}"#);
    r.try_claude();
    r.at(NOW + 2.0 * 86_400.0);
    r.http.answer(MODELS_URL, 500, "oops");
    r.try_claude();
    assert_eq!(r.model_requests().len(), 2);
    let logs = r.logs.lock().unwrap().clone();
    assert_eq!(logs.len(), 1, "once per run: {logs:?}");
    assert!(logs[0].contains("status 401"), "{logs:?}");
    assert!(!logs[0].contains("test-access-1") && !logs[0].contains("leaked"));
}

#[test]
fn a_refused_login_is_not_asked_again_for_a_day_and_a_failure_for_15_minutes() {
    let r = rig("refused", true, &live_login(None));
    r.http.answer(MODELS_URL, 403, "");
    r.try_claude();
    assert_eq!(r.model_requests().len(), 1);
    r.at(NOW + 3_600.0);
    r.try_claude();
    assert_eq!(r.model_requests().len(), 1);
    r.at(NOW + 86_400.0 + 1.0);
    r.http.answer(MODELS_URL, 503, "");
    r.try_claude();
    assert_eq!(r.model_requests().len(), 2);
    r.at(NOW + 86_400.0 + 600.0);
    r.try_claude();
    assert_eq!(r.model_requests().len(), 2);
    r.at(NOW + 86_400.0 + 1_000.0);
    r.try_claude();
    assert_eq!(r.model_requests().len(), 3, "no answer, so tried again");
}

#[test]
fn a_401_or_a_429_holds_off_only_15_minutes() {
    for status in [401, 429] {
        let r = rig(&format!("short-{status}"), true, &live_login(None));
        r.http.answer(MODELS_URL, status, "");
        r.try_claude();
        assert_eq!(r.model_requests().len(), 1, "{status}");
        r.at(NOW + 600.0);
        r.try_claude();
        assert_eq!(r.model_requests().len(), 1, "{status}: within 15 minutes");
        r.at(NOW + 1_000.0);
        r.try_claude();
        assert_eq!(r.model_requests().len(), 2, "{status}: asked again");
    }
}

#[test]
fn a_new_live_token_ends_a_refusal() {
    let r = rig("refused-new-token", true, &live_login(None));
    r.http.answer(MODELS_URL, 403, "");
    r.try_claude();
    assert_eq!(r.model_requests().len(), 1);
    r.at(NOW + 3_600.0);
    r.try_claude();
    assert_eq!(r.model_requests().len(), 1);
    r.chain.put(
        LIVE_SERVICE,
        "me",
        r#"{"claudeAiOauth":{"accessToken":"test-access-2"}}"#,
    );
    r.http.answer(MODELS_URL, 200, MODELS_LIST);
    r.at(NOW + 7_200.0);
    r.try_claude();
    let seen = r.model_requests();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].1.as_deref(), Some("test-access-2"));
    assert_eq!(r.cache().get(Tool::Claude).unwrap().0, NOW + 7_200.0);
}

const CLAUDE_CODE_CONFIG: &str = r#"{"oauthAccount": {"emailAddress": "one@example.com"},
  "additionalModelOptionsCache": [
    {"value": "claude-fable-5-3[1m]", "label": "Fable", "description": "Fable 5.3 · Most capable"}]}"#;

#[test]
fn claude_code_s_own_list_stands_in_until_anthropic_s_is_read() {
    let r = rig("fallback", true, &live_login(None));
    r.tmp.write("claude-code/.claude.json", CLAUDE_CODE_CONFIG);
    let config = r.tmp.path("claude-code/.claude.json");
    let before = std::fs::read(&config).unwrap();
    r.http.answer(MODELS_URL, 401, "");
    let reply = r.get("claude").unwrap();
    r.jobs.run();
    let fable = reply["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "claude-fable-5-3")
        .expect("Claude Code's model is listed")
        .clone();
    assert_eq!(fable["name"], "Fable 5.3");
    assert_eq!(fable["tier"], "current");
    assert!(reply["fetchedAt"].as_f64().is_some(), "the file's mtime");
    assert!(r.service.is_allowed(Tool::Claude, "claude-fable-5-3[1m]"));
    assert_eq!(std::fs::read(&config).unwrap(), before, "never written");

    r.at(NOW + 2.0 * 86_400.0);
    r.http.answer(MODELS_URL, 200, MODELS_LIST);
    r.try_claude();
    let reply = r.get("claude").unwrap();
    assert_eq!(reply["fetchedAt"], NOW + 2.0 * 86_400.0);

    let r = rig("fallback-expired", true, &live_login(Some(1_000)));
    r.tmp.write("claude-code/.claude.json", CLAUDE_CODE_CONFIG);
    r.try_claude();
    assert!(r.model_requests().is_empty());
    assert!(ids(&r.get("claude").unwrap()).contains(&"claude-fable-5-3".to_string()));
}

#[test]
fn agy_options_seen_are_cached_and_announced() {
    let r = rig("agy", false, &live_login(None));
    let options = ConfigOption::parse(Some(&json!([
        {"id": "model", "name": "Model", "type": "select", "currentValue": "m1",
         "options": [{"value": "m1", "name": "Model One"}, {"value": "m2", "name": "Model Two"}]},
        {"id": "thought_level", "name": "Thinking Level", "type": "select", "currentValue": "medium",
         "options": [{"value": "low", "name": "Low"}, {"value": "medium", "name": "Medium"}]},
        {"id": "mode", "name": "Mode", "type": "select", "currentValue": "default",
         "options": [{"value": "default", "name": "Default"}]},
    ])));
    r.service.record_agy_options(&options);
    let reply = r.get("antigravity").unwrap();
    assert_eq!(ids(&reply), ["m1", "m2"]);
    assert_eq!(reply["models"][1]["name"], "Model Two");
    assert_eq!(reply["models"][0]["efforts"], json!(["low", "medium"]));
    assert_eq!(reply["models"][0]["defaultEffort"], "medium");
    assert_eq!(reply["fetchedAt"], NOW);
    assert_eq!(r.cache().get(Tool::Antigravity).unwrap().1.len(), 2);
    assert_eq!(
        r.room.named("catalog.changed"),
        [json!({"tool": "antigravity"})]
    );

    r.service.record_agy_options(&options);
    assert_eq!(r.room.named("catalog.changed").len(), 1);
    r.service.record_agy_options(&[]);
    assert_eq!(ids(&r.get("antigravity").unwrap()), ["m1", "m2"]);
}

#[test]
fn agy_options_seen_keep_the_efforts_a_models_listing_gave() {
    let r = rig("agy-merge", false, &live_login(None));
    r.service.store_live(
        Tool::Antigravity,
        &[
            LiveModel {
                id: "m1".into(),
                efforts: vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()],
                ..LiveModel::default()
            },
            LiveModel {
                id: "m2".into(),
                efforts: vec!["low".into(), "medium".into(), "high".into()],
                ..LiveModel::default()
            },
        ],
    );
    let options = ConfigOption::parse(Some(&json!([
        {"id": "model", "name": "Model", "type": "select", "currentValue": "m1",
         "options": [{"value": "m1", "name": "One"}, {"value": "m2", "name": "Two"}, {"value": "m3", "name": "Three"}]},
        {"id": "thought_level", "name": "Thinking Level", "type": "select", "currentValue": "medium",
         "options": [{"value": "low", "name": "Low"}, {"value": "medium", "name": "Medium"}, {"value": "high", "name": "High"}]},
    ])));
    r.service.record_agy_options(&options);
    let reply = r.get("antigravity").unwrap();
    assert_eq!(
        reply["models"][0]["efforts"],
        json!(["low", "medium", "high", "xhigh"]),
        "a session's shorter list does not drop xhigh"
    );
    assert_eq!(
        reply["models"][1]["efforts"],
        json!(["low", "medium", "high"])
    );
    assert_eq!(
        reply["models"][2]["efforts"],
        json!(["low", "medium", "high"]),
        "a model never listed takes the session's levels"
    );
}

pub fn claude_catalog(
    tag: &str,
    body: &str,
) -> (
    Arc<CatalogService>,
    Arc<ScriptedHttp>,
    Box<dyn std::any::Any>,
) {
    let r = rig(tag, true, &live_login(None));
    r.http.answer(MODELS_URL, 200, body);
    let (service, http) = (r.service.clone(), r.http.clone());
    (service, http, Box::new(r))
}

#[test]
fn an_empty_claude_list_is_an_error_and_keeps_the_cache() {
    let r = rig("claude-empty", true, &live_login(None));
    let kept = [LiveModel {
        id: "claude-kept".into(),
        ..LiveModel::default()
    }];
    r.service.store_live(Tool::Claude, &kept);
    r.http.answer(MODELS_URL, 200, r#"{"data":[]}"#);
    assert_eq!(
        r.service.read_claude_now().unwrap_err(),
        "Anthropic listed no models"
    );
    assert_eq!(r.service.live_models(Tool::Claude), kept);

    r.at(NOW + 2.0 * 86_400.0);
    r.http.answer(MODELS_URL, 200, r#"{"data":[]}"#);
    r.try_claude();
    assert_eq!(
        r.service.live_models(Tool::Claude),
        kept,
        "the background fetch keeps it too"
    );
    assert!(r
        .logs
        .lock()
        .unwrap()
        .iter()
        .any(|l| l.contains("Anthropic listed no models")));
}

#[test]
fn claude_is_asked_only_for_its_models_at_anthropics_host_and_not_in_a_loop() {
    let r = rig("claude-rate", true, &live_login(None));
    r.http.answer(MODELS_URL, 200, MODELS_LIST);
    let first = r.service.read_claude_now().unwrap();
    assert!(!first.is_empty());
    let again = r.service.read_claude_now().unwrap_err();
    assert!(again.contains("less than a minute"), "{again}");
    assert_eq!(r.model_requests().len(), 1, "the second call never left");

    r.at(NOW + 61.0);
    r.http.answer(MODELS_URL, 200, MODELS_LIST);
    r.service.read_claude_now().unwrap();
    assert_eq!(r.model_requests().len(), 2);
    for (url, _) in r.http.seen() {
        if url != PROFILE_URL {
            assert!(url.starts_with("https://api.anthropic.com/"), "{url}");
        }
    }
}

#[test]
fn a_refused_login_is_not_asked_again_by_a_manual_read_either() {
    let r = rig("claude-refused", true, &live_login(None));
    r.http.answer(MODELS_URL, 403, "{}");
    let why = r.service.read_claude_now().unwrap_err();
    assert!(why.contains("403"), "{why}");
    r.at(NOW + 120.0);
    let why = r.service.read_claude_now().unwrap_err();
    assert!(why.contains("refused"), "{why}");
    assert_eq!(r.model_requests().len(), 1);
    r.at(NOW + 2.0 * 86_400.0);
    r.http.answer(MODELS_URL, 403, "{}");
    r.try_claude();
    assert_eq!(r.model_requests().len(), 2, "a day later it asks again");
}

#[test]
fn notchling_agent_options_seen_are_its_own_catalog() {
    let r = rig("agent-options", false, &live_login(None));
    assert_eq!(ids(&r.get("notchling").unwrap()), Vec::<String>::new());
    let options = ConfigOption::parse(Some(&json!([
        {"id": "model", "name": "Model", "type": "select", "currentValue": "local-a",
         "options": [{"value": "local-a", "name": "Local A"}, {"value": "local-b", "name": "Local B"}]},
        {"id": "effort", "name": "Effort", "type": "select", "currentValue": "high",
         "options": [{"value": "low", "name": "Low"}, {"value": "high", "name": "High"}]},
    ])));
    r.service.merge_options(Tool::Notchling, &options);
    let reply = r.get("notchling").unwrap();
    assert_eq!(reply["tool"], "notchling");
    assert_eq!(ids(&reply), ["local-a", "local-b"]);
    assert_eq!(reply["models"][1]["name"], "Local B");
    assert_eq!(reply["models"][0]["efforts"], json!(["low", "high"]));
    assert_eq!(reply["models"][0]["defaultEffort"], "high");
    assert_eq!(reply["models"][1]["defaultEffort"], Value::Null);
    assert_eq!(
        r.room.named("catalog.changed"),
        [json!({"tool": "notchling"})]
    );
    assert!(r.service.is_allowed(Tool::Notchling, "local-b"));
    assert!(!r.service.is_allowed(Tool::Notchling, "claude-opus-4-1"));
    assert_eq!(ids(&r.get("antigravity").unwrap()), Vec::<String>::new());
    assert_eq!(
        ids(&r.get("notchling-agent").unwrap()),
        ["local-a", "local-b"]
    );
}

fn agent_options(
    current: &str,
    models: &[&str],
    effort: &str,
    efforts: &[&str],
) -> Vec<ConfigOption> {
    let values = |list: &[&str]| -> Vec<Value> {
        list.iter()
            .map(|v| json!({"value": v, "name": v.to_uppercase()}))
            .collect()
    };
    ConfigOption::parse(Some(&json!([
        {"id": "model", "name": "Model", "type": "select", "currentValue": current,
         "options": values(models)},
        {"id": "effort", "name": "Effort", "type": "select", "currentValue": effort,
         "options": values(efforts)},
    ])))
}

#[test]
fn agent_sessions_on_different_endpoints_add_up_and_never_overwrite_each_other() {
    let r = rig("agent-merge", false, &live_login(None));
    let first = agent_options("a1", &["a1", "a2"], "high", &["low", "high"]);
    let second = agent_options("b1", &["b1"], "medium", &["low", "medium", "high", "xhigh"]);
    r.service.merge_options(Tool::Notchling, &first);
    r.service.merge_options(Tool::Notchling, &second);
    let reply = r.get("notchling").unwrap();
    assert_eq!(ids(&reply), ["a1", "a2", "b1"]);
    assert_eq!(reply["models"][0]["efforts"], json!(["low", "high"]));
    assert_eq!(reply["models"][0]["defaultEffort"], "high");
    assert_eq!(reply["models"][1]["defaultEffort"], Value::Null);
    assert_eq!(
        reply["models"][2]["efforts"],
        json!(["low", "medium", "high", "xhigh"])
    );
    assert_eq!(reply["models"][2]["defaultEffort"], "medium");
    assert_eq!(r.room.named("catalog.changed").len(), 2);

    r.at(NOW + 50.0);
    let narrower = agent_options("a1", &["a1"], "low", &["low"]);
    r.service.merge_options(Tool::Notchling, &narrower);
    r.service.merge_options(Tool::Notchling, &second);
    let again = r.get("notchling").unwrap();
    assert_eq!(
        again, reply,
        "a narrower or repeated session changes nothing"
    );
    assert_eq!(again["fetchedAt"], NOW);
    assert_eq!(r.room.named("catalog.changed").len(), 2);

    let wider = agent_options("a2", &["a2"], "low", &["low", "medium"]);
    r.service.merge_options(Tool::Notchling, &wider);
    let widened = r.get("notchling").unwrap();
    assert_eq!(ids(&widened), ["a1", "a2", "b1"]);
    assert_eq!(
        widened["models"][1]["efforts"],
        json!(["low", "medium", "high"])
    );
    assert_eq!(widened["models"][1]["defaultEffort"], "low");
    assert_eq!(widened["fetchedAt"], NOW + 50.0);
    assert_eq!(r.room.named("catalog.changed").len(), 3);
}

#[test]
fn a_family_name_starts_the_newest_model_and_the_rest_is_answered_with_what_is_offered() {
    let newer = LiveModel {
        id: "claude-fable-5-3".into(),
        ..LiveModel::default()
    };
    let (_tmp, service) = seeded("family-names", &[newer], None);
    assert_eq!(
        service.newest_of("fable").as_deref(),
        Some("claude-fable-5-3")
    );
    for name in ["opus", "sonnet", "haiku", "fable", "claude-fable-5-3"] {
        assert!(service.starts(name), "{name}");
        assert_eq!(service.instead_of(name), None, "{name}");
    }
    for name in [
        "", "claude", "claude-", "gpt-6", "opus-5", "Opus", "default",
    ] {
        let offered = service.instead_of(name).unwrap_or_default();
        let families = offered.iter().take_while(|n| !n.starts_with("claude-"));
        let mut families: Vec<&str> = families.map(String::as_str).collect();
        families.sort_unstable();
        assert_eq!(families, ["fable", "haiku", "opus", "sonnet"], "{name:?}");
        assert!(offered.contains(&"claude-fable-5-3".to_string()));
    }
}
