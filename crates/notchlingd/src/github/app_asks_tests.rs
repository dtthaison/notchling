use crate::acting_ops_tests::FakeRoom;
use crate::cited::Cited;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::github_app_asks::{GithubAppAsks, FLOW_LIFE_MS};
use crate::github_app_ops::tests::{linked, rig, Rig};
use crate::github_app_ops::KeyVault;
use crate::inbox_ops::InboxOps;
use crate::op_group::OpGroup;
use notchling_engine::consent::GITHUB_APP;
use notchling_events::MemorySink;
use notchling_local_api::{ops, ApiError, OpSpec};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Asks {
    consent: Arc<ConsentOps>,
    asks: Arc<GithubAppAsks>,
    refreshed: Arc<AtomicUsize>,
    app: Rig,
}

impl Drop for Asks {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn asks(tag: &str) -> Asks {
    let app = rig(tag);
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(app.dir.path("inbox"), room.clone());
    let consent = consent(room, inbox, Arc::new(MemorySink::new()));
    let refreshed = Arc::new(AtomicUsize::new(0));
    let count = refreshed.clone();
    let asks = GithubAppAsks::new(
        consent.clone(),
        app.ops.clone(),
        Arc::new(|| 1_000),
        Arc::new(move |ops| {
            count.fetch_add(1, Ordering::Relaxed);
            ops.refresh_all();
        }),
    );
    Asks {
        consent,
        asks,
        refreshed,
        app,
    }
}

fn reason(e: &ApiError) -> &str {
    e.data
        .as_ref()
        .and_then(|d| d["reason"].as_str())
        .unwrap_or_default()
}

impl Asks {
    fn ask(&self, action: &str, inner: Value) -> Result<Value, ApiError> {
        self.asks.call(
            &agent_caller(),
            ops::GITHUB_APP_REQUEST,
            &json!({"action": action, "args": inner, "reason": "the reviewer needs a bot"}),
        )
    }

    fn card(&self, action: &str, inner: Value) -> String {
        let reply = self.ask(action, inner).expect("ask");
        assert_eq!(reply["state"], "waiting", "{reply}");
        reply["request"]["id"].as_str().unwrap().to_string()
    }

    fn approve(&self, id: &str) -> Result<Value, ApiError> {
        let row = self.consent.get_row(id).unwrap();
        let op = row.change["apply"]["op"].as_str().unwrap().to_string();
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        let app = self.app.ops.clone();
        let named = op.clone();
        Cited::apply(&*self.asks, &app_caller(), &op, &args, &move |given| {
            app.call(&app_caller(), &named, given)
        })
    }

    fn state(&self, id: &str) -> String {
        self.consent.get_row(id).unwrap().state.as_str().to_string()
    }
}

#[test]
fn the_request_is_an_agent_act_and_the_flow_is_the_apps() {
    let a = asks("gh-asks-tiers");
    assert_eq!(
        a.asks.spec(ops::GITHUB_APP_REQUEST),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(a.asks.spec(ops::GITHUB_APP_FLOW), Some(OpSpec::APP));
    assert!(a.asks.spec(ops::GITHUB_APP_CREATE).is_none());
    let cited: &dyn Cited = &*a.asks;
    assert!(cited.claims(ops::GITHUB_APP_FLOW, &json!({"consentId": "c"})));
    assert!(cited.claims(ops::GITHUB_APP_FORGET, &json!({"consentId": "c"})));
    assert!(!cited.claims(ops::GITHUB_APP_FORGET, &json!({})));
    assert!(!cited.claims(ops::GITHUB_APP_CREATE, &json!({"consentId": "c"})));
}

#[test]
fn create_opens_a_card_whose_yes_opens_the_apps_flow_and_ends_done_when_linked() {
    let a = asks("gh-asks-create");
    let id = a.card("create", json!({"features": "verifier,reviewer"}));
    let row = a.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, GITHUB_APP);
    assert_eq!(row.change["apply"]["op"], ops::GITHUB_APP_FLOW);
    assert_eq!(row.change["apply"]["args"]["features"], "verifier,reviewer");
    let opened = a.approve(&id).unwrap();
    assert_eq!(opened["open"], "github");
    assert_eq!(opened["action"], "create");
    a.asks.tick(2_000);
    assert_ne!(a.state(&id), "applied");
    linked(&a.app);
    a.asks.tick(3_000);
    assert_eq!(a.state(&id), "applied");
    let stored = a.consent.get_row(&id).unwrap();
    let said = serde_json::to_string(&stored.result).unwrap();
    assert!(said.contains("\"done\":true"), "{said}");
    assert!(!said.contains("github-key"));
}

#[test]
fn a_flow_never_finished_fails_after_its_life() {
    let a = asks("gh-asks-late");
    let id = a.card("link", json!({}));
    a.approve(&id).unwrap();
    a.asks.tick(1_000 + FLOW_LIFE_MS - 1);
    assert_ne!(a.state(&id), "failed");
    a.asks.tick(1_000 + FLOW_LIFE_MS);
    assert_eq!(a.state(&id), "failed");
}

#[test]
fn cards_used_before_a_restart_resume_or_fail_at_start() {
    let a = asks("gh-asks-restart");
    let far = i64::MAX / 4;
    let take = |id: &str| {
        let row = a.consent.get_row(id).unwrap();
        a.consent
            .take_for_app(&app_caller(), id, GITHUB_APP, Some(&row.target))
            .unwrap();
        assert_eq!(a.state(id), "applying");
    };
    let flow = a.card("link", json!({}));
    take(&flow);
    linked(&a.app);
    let forget = a.card("forget", json!({"keepKey": true}));
    take(&forget);
    let again = GithubAppAsks::new(
        a.consent.clone(),
        a.app.ops.clone(),
        Arc::new(move || far),
        Arc::new(|_| {}),
    );
    assert_eq!(a.state(&forget), "failed");
    again.tick(far + 1);
    assert_eq!(a.state(&flow), "applied");
}

#[test]
fn forget_runs_on_yes_and_is_refused_without_a_bot() {
    let a = asks("gh-asks-forget");
    assert_eq!(reason(&a.ask("forget", json!({})).unwrap_err()), "no_app");
    linked(&a.app);
    assert_eq!(reason(&a.ask("create", json!({})).unwrap_err()), "has_app");
    let id = a.card("forget", json!({"keepKey": true}));
    a.approve(&id).unwrap();
    assert_eq!(a.state(&id), "applied");
    assert!(!a.app.ops.has_app("personal").unwrap());
    assert!(a.app.vault.has("personal", "github-key"));
}

#[test]
fn bad_requests_are_refused() {
    let a = asks("gh-asks-bad");
    assert!(a.ask("delete", json!({})).is_err());
    assert!(a.ask("create", json!({"features": "admin"})).is_err());
    assert!(a.ask("create", json!({"org": "nowhere"})).is_err());
}

#[test]
fn the_tick_refreshes_installations_once_an_hour() {
    let a = asks("gh-asks-hourly");
    linked(&a.app);
    let far = i64::MAX / 4;
    let count = || a.refreshed.load(Ordering::Relaxed);
    a.asks.tick(far);
    let first = count();
    assert!(first >= 1);
    a.asks.tick(far + 10_000);
    assert_eq!(count(), first);
    a.asks.tick(far + crate::github_app_ops::REFRESH_EVERY_MS);
    assert_eq!(count(), first + 1);
}
