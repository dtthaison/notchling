use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::cited::Cited;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, shell, verified};
use crate::inbox_ops::InboxOps;
use crate::late_emit::Events;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::consent::ConsentStore;
use notchling_engine::search::models::manifest::manifest;
use notchling_events::{MemorySink, Salt};
use notchling_local_api::{AgentIdentity, OpSpec};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::Mutex;

type Written = Arc<Mutex<Vec<(String, Value, Option<String>)>>>;
type Script = Arc<Mutex<Vec<Option<Semantic>>>>;

struct Rig {
    consent: Arc<ConsentOps>,
    asks: Arc<ModelAsks>,
    status: Arc<Mutex<Value>>,
    now: Arc<Mutex<Semantic>>,
    written: Written,
    refreshes: Arc<AtomicUsize>,
    cancels: Arc<Mutex<Vec<String>>>,
    runs: Arc<AtomicUsize>,
    broken: Arc<AtomicBool>,
    script: Script,
    clock: Arc<AtomicI64>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn model() -> String {
    manifest().models[0].id.clone()
}

fn reason(e: &ApiError) -> String {
    e.data
        .as_ref()
        .and_then(|d| d["reason"].as_str())
        .unwrap_or_default()
        .to_string()
}

fn semantic(on: bool, paused: bool, range: &str) -> Semantic {
    Semantic {
        on,
        paused,
        range: range.to_string(),
    }
}

fn rig(tag: &str) -> (Rig, TempDir) {
    rig_as(tag, verified("parent"))
}

fn rig_as(tag: &str, who: AgentIdentity) -> (Rig, TempDir) {
    let tmp = TempDir::new(&format!("embed-asks-{tag}"));
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = ConsentOps::with_clock(
        Arc::new(ConsentStore::in_memory_for_tests()),
        room,
        Some(inbox),
        Some(Events::fixed(Arc::new(MemorySink::new()), Salt([3; 32]))),
        Arc::new(crate::acting_ops::now_ms),
    );
    consent.bind_identity(Arc::new(move |_| who.clone()));
    consent.start();
    let status = Arc::new(Mutex::new(json!({
        "state": "ready",
        "models": [{"id": model(), "present": true}],
        "fetch": [],
    })));
    let now = Arc::new(Mutex::new(semantic(true, false, "30d")));
    let written: Written = Arc::new(Mutex::new(Vec::new()));
    let refreshes = Arc::new(AtomicUsize::new(0));
    let cancels = Arc::new(Mutex::new(Vec::new()));
    let broken = Arc::new(AtomicBool::new(false));
    let script: Script = Arc::new(Mutex::new(Vec::new()));
    let clock = Arc::new(AtomicI64::new(1_000_000_000));
    let read_now = now.clone();
    let write_now = now.clone();
    let log = written.clone();
    let poked = refreshes.clone();
    let cancelled = cancels.clone();
    let failing = broken.clone();
    let scripted = script.clone();
    let ticks = clock.clone();
    let controls = Controls {
        read: Arc::new(move || {
            if failing.load(Ordering::SeqCst) {
                return Err("unreadable".to_string());
            }
            let mut next = scripted.lock().unwrap();
            let mut now = read_now.lock().unwrap();
            if !next.is_empty() {
                if let Some(moved) = next.remove(0) {
                    *now = moved;
                }
            }
            Ok(now.clone())
        }),
        now: Arc::new(move || ticks.load(Ordering::SeqCst)),
        write: Arc::new(move |key: &str, value: &Value, ask: Option<&str>| {
            log.lock()
                .unwrap()
                .push((key.to_string(), value.clone(), ask.map(str::to_string)));
            let mut now = write_now.lock().unwrap();
            match key {
                ON_KEY => now.on = value.as_bool().unwrap(),
                PAUSED_KEY => now.paused = value.as_bool().unwrap(),
                _ => now.range = value.as_str().unwrap().to_string(),
            }
            Ok(())
        }),
        refresh: Arc::new(move || {
            poked.fetch_add(1, Ordering::SeqCst);
        }),
        cancel: Arc::new(move |id: &str| {
            cancelled.lock().unwrap().push(id.to_string());
            true
        }),
    };
    let read = status.clone();
    let asks = ModelAsks::with_controls(
        consent.clone(),
        Arc::new(move || read.lock().unwrap().clone()),
        controls,
    );
    (
        Rig {
            consent,
            asks,
            status,
            now,
            written,
            refreshes,
            cancels,
            runs: Arc::new(AtomicUsize::new(0)),
            broken,
            script,
            clock,
        },
        tmp,
    )
}

impl Rig {
    fn call(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.asks.call(&agent_caller(), op, &args)
    }

    fn cards(&self) -> usize {
        self.consent.store().open_rows().unwrap().len()
    }

    fn writes(&self) -> usize {
        self.written.lock().unwrap().len()
    }

    fn set_now(&self, value: Semantic) {
        *self.now.lock().unwrap() = value;
    }

    fn now(&self) -> Semantic {
        self.now.lock().unwrap().clone()
    }

    fn card(&self, op: &str, args: Value) -> String {
        let reply = self.call(op, args).unwrap();
        assert_eq!(reply["state"], "waiting", "{reply}");
        assert!(reply.get("free").is_none(), "{reply}");
        reply["request"]["id"].as_str().unwrap().to_string()
    }

    fn apply(&self, id: &str) -> Result<Value, ApiError> {
        let row = self.consent.get_row(id).unwrap();
        let op = row.change["apply"]["op"].as_str().unwrap().to_string();
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        let runs = self.runs.clone();
        Cited::apply(&*self.asks, &app_caller(), &op, &args, &move |_| {
            runs.fetch_add(1, Ordering::SeqCst);
            Ok(json!({"removed": true}))
        })
    }
}

#[test]
fn each_new_op_is_an_agent_act_and_the_app_ops_are_claimed_only_with_a_card() {
    let (r, _tmp) = rig("tier");
    for op in [
        ops::EMBED_REQUEST_SETTINGS,
        ops::EMBED_REQUEST_REMOVE,
        ops::EMBED_REQUEST_REFRESH,
        ops::EMBED_REQUEST_CANCEL,
    ] {
        assert_eq!(r.asks.spec(op), Some(OpSpec::AGENT_ACTS), "{op}");
    }
    for op in [ops::EMBED_SETTINGS, ops::EMBED_REMOVE] {
        assert_eq!(r.asks.spec(op), None, "{op}");
    }
    let cited: &dyn Cited = &*r.asks;
    assert!(cited.claims(ops::EMBED_REMOVE, &json!({"model": "m", "consentId": "c1"})));
    assert!(cited.claims(ops::EMBED_SETTINGS, &json!({"on": true, "consentId": "c1"})));
    assert!(!cited.claims(ops::EMBED_REMOVE, &json!({"model": "m"})));
    assert!(!cited.claims(ops::EMBED_SETTINGS, &json!({"docs": []})));
    assert!(!cited.claims(ops::EMBED_REFRESH, &json!({"consentId": "c1"})));
    assert!(!cited.claims(ops::EMBED_FETCH_CANCEL, &json!({"consentId": "c1"})));
}

#[test]
fn only_turning_on_resuming_or_a_longer_range_widens() {
    let now = semantic(true, false, "30d");
    let rows = changes(&now, Some(false), Some(true), Some("14d"));
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r["wider"] == json!(false)), "{rows:?}");
    let now = semantic(false, true, "14d");
    let rows = changes(&now, Some(true), Some(false), Some("all"));
    assert!(rows.iter().all(|r| r["wider"] == json!(true)), "{rows:?}");
    assert_eq!(
        rows[2],
        json!({"field": "range", "from": "14d", "to": "all", "wider": true})
    );
    assert!(changes(&now, Some(false), Some(true), Some("14d")).is_empty());
    assert!(changes(&now, None, None, None).is_empty());
}

#[test]
fn turning_off_pausing_and_a_shorter_range_apply_at_once_with_no_card() {
    let (r, _tmp) = rig("narrow");
    let reply = r
        .call(ops::EMBED_REQUEST_SETTINGS, json!({"range": "14d"}))
        .unwrap();
    assert_eq!(reply["free"], true);
    assert_eq!(reply["state"], "applied");
    assert_eq!(reply["changes"][0]["to"], "14d");
    let reply = r
        .call(ops::EMBED_REQUEST_SETTINGS, json!({"paused": true}))
        .unwrap();
    assert_eq!(
        (reply["free"].clone(), reply["state"].clone()),
        (json!(true), json!("applied"))
    );
    let reply = r
        .call(ops::EMBED_REQUEST_SETTINGS, json!({"on": false}))
        .unwrap();
    assert_eq!(
        (reply["free"].clone(), reply["state"].clone()),
        (json!(true), json!("applied"))
    );
    assert_eq!(r.cards(), 0);
    assert_eq!(r.now(), semantic(false, true, "14d"));
    let written = r.written.lock().unwrap().clone();
    assert_eq!(
        written,
        vec![
            (RANGE_KEY.to_string(), json!("14d"), None),
            (PAUSED_KEY.to_string(), json!(true), None),
            (ON_KEY.to_string(), json!(false), None),
        ]
    );
}

#[test]
fn widening_makes_one_card_naming_every_change_and_changes_nothing_until_yes() {
    let (r, _tmp) = rig("widen");
    r.set_now(semantic(false, true, "14d"));
    let id = r.card(
        ops::EMBED_REQUEST_SETTINGS,
        json!({"on": true, "paused": false, "range": "all"}),
    );
    assert_eq!(r.cards(), 1);
    assert_eq!(r.writes(), 0);
    assert_eq!(r.now(), semantic(false, true, "14d"));
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, MODEL);
    assert_eq!(row.change["action"], SETTINGS_ACTION);
    assert_eq!(row.change["apply"]["op"], ops::EMBED_SETTINGS);
    let lines: Vec<&str> = row
        .facts
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["line"].as_str().unwrap())
        .collect();
    assert_eq!(
        lines,
        [
            "consent-model-search",
            "consent-model-indexing",
            "consent-model-range"
        ]
    );
    assert_eq!(row.facts[0]["args"], json!({"from": "off", "to": "on"}));
    assert_eq!(
        row.facts[1]["args"],
        json!({"from": "paused", "to": "running"})
    );
    assert_eq!(row.facts[2]["args"], json!({"from": "14d", "to": "all"}));
    r.apply(&id).unwrap();
    assert_eq!(r.now(), semantic(true, false, "all"));
    assert_eq!(r.runs.load(Ordering::SeqCst), 0);
    let written = r.written.lock().unwrap().clone();
    assert_eq!(written.len(), 3);
    assert!(written
        .iter()
        .all(|(_, _, ask)| ask.as_deref() == Some(id.as_str())));
    assert!(r.apply(&id).is_err());
    assert_eq!(r.writes(), 3);
}

#[test]
fn a_narrowing_asked_with_a_widening_goes_on_the_same_card() {
    let (r, _tmp) = rig("mixed");
    let id = r.card(
        ops::EMBED_REQUEST_SETTINGS,
        json!({"paused": true, "range": "all"}),
    );
    assert_eq!(r.cards(), 1);
    assert_eq!(r.writes(), 0);
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.change["changes"].as_array().unwrap().len(), 2);
    assert_eq!(
        row.change["apply"]["args"],
        json!({"paused": true, "range": "all"})
    );
}

#[test]
fn a_no_leaves_the_settings_as_they_were() {
    let (r, _tmp) = rig("no");
    let id = r.card(ops::EMBED_REQUEST_SETTINGS, json!({"range": "all"}));
    assert!(r.consent.deny_by_app(&id));
    assert!(r.apply(&id).is_err());
    assert_eq!(r.writes(), 0);
    assert_eq!(r.now(), semantic(true, false, "30d"));
}

#[test]
fn a_settings_card_is_stale_when_they_changed_meanwhile() {
    let (r, _tmp) = rig("stale");
    let id = r.card(ops::EMBED_REQUEST_SETTINGS, json!({"range": "all"}));
    r.set_now(semantic(true, true, "30d"));
    let err = r.apply(&id).unwrap_err();
    assert_eq!(reason(&err), "stale");
    assert_eq!(r.writes(), 0);
    assert_eq!(r.now(), semantic(true, true, "30d"));
}

#[test]
fn nothing_to_change_or_a_bad_value_is_refused() {
    let (r, _tmp) = rig("same");
    let err = r
        .call(
            ops::EMBED_REQUEST_SETTINGS,
            json!({"on": true, "range": "30d"}),
        )
        .unwrap_err();
    assert_eq!(reason(&err), "no_change");
    for args in [
        json!({}),
        json!({"range": "7d"}),
        json!({"on": "yes"}),
        json!({"paused": 1}),
    ] {
        let err = r
            .call(ops::EMBED_REQUEST_SETTINGS, args.clone())
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest, "{args}");
    }
    assert_eq!((r.cards(), r.writes()), (0, 0));
}

#[test]
fn a_dry_run_opens_no_card_and_changes_nothing() {
    let (r, _tmp) = rig("dry");
    let wide = r
        .call(
            ops::EMBED_REQUEST_SETTINGS,
            json!({"range": "all", "dryRun": true}),
        )
        .unwrap();
    assert_eq!(
        (wide["dryRun"].clone(), wide["would"].clone()),
        (json!(true), json!("ask"))
    );
    let narrow = r
        .call(
            ops::EMBED_REQUEST_SETTINGS,
            json!({"on": false, "dryRun": true}),
        )
        .unwrap();
    assert_eq!(narrow["would"], "apply");
    let remove = r
        .call(
            ops::EMBED_REQUEST_REMOVE,
            json!({"model": model(), "dryRun": true}),
        )
        .unwrap();
    assert_eq!(remove["would"], "ask");
    let refresh = r
        .call(ops::EMBED_REQUEST_REFRESH, json!({"dryRun": true}))
        .unwrap();
    assert_eq!(refresh["would"], "apply");
    r.status.lock().unwrap()["fetch"] = json!([{"model": model(), "state": "downloading"}]);
    let cancel = r
        .call(
            ops::EMBED_REQUEST_CANCEL,
            json!({"model": model(), "dryRun": true}),
        )
        .unwrap();
    assert_eq!(cancel["would"], "apply");
    assert_eq!(r.cards(), 0);
    assert_eq!(r.writes(), 0);
    assert_eq!(r.refreshes.load(Ordering::SeqCst), 0);
    assert!(r.cancels.lock().unwrap().is_empty());
    assert_eq!(r.now(), semantic(true, false, "30d"));
}

#[test]
fn removing_asks_on_a_card_naming_the_model_and_its_size_and_runs_only_on_yes() {
    let (r, _tmp) = rig("remove");
    let id = r.card(ops::EMBED_REQUEST_REMOVE, json!({"model": model()}));
    assert_eq!(r.cards(), 1);
    assert_eq!(r.runs.load(Ordering::SeqCst), 0);
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, MODEL);
    assert_eq!(row.change["action"], REMOVE_ACTION);
    assert_eq!(row.change["apply"]["op"], ops::EMBED_REMOVE);
    assert_eq!(row.change["apply"]["args"], json!({"model": model()}));
    let entry = &manifest().models[0];
    assert_eq!(row.facts[0]["line"], "consent-model-remove");
    assert_eq!(
        row.facts[0]["args"]["size"],
        json!((entry.kept_bytes / MB).to_string())
    );
    assert_eq!(row.facts[0]["args"]["model"], json!(title_of(entry)));
    let reply = r.apply(&id).unwrap();
    assert_eq!(reply["removed"], true);
    assert_eq!(r.runs.load(Ordering::SeqCst), 1);
    assert!(r.apply(&id).is_err());
    assert_eq!(r.runs.load(Ordering::SeqCst), 1);
}

#[test]
fn a_no_never_removes_and_a_model_already_gone_is_stale() {
    let (r, _tmp) = rig("remove-no");
    let id = r.card(ops::EMBED_REQUEST_REMOVE, json!({"model": model()}));
    assert!(r.consent.deny_by_app(&id));
    assert!(r.apply(&id).is_err());
    assert_eq!(r.runs.load(Ordering::SeqCst), 0);
    let (r, _tmp2) = rig("remove-stale");
    let id = r.card(ops::EMBED_REQUEST_REMOVE, json!({"model": model()}));
    r.status.lock().unwrap()["models"][0]["present"] = json!(false);
    assert_eq!(reason(&r.apply(&id).unwrap_err()), "stale");
    assert_eq!(r.runs.load(Ordering::SeqCst), 0);
    let err = r
        .call(ops::EMBED_REQUEST_REMOVE, json!({"model": model()}))
        .unwrap_err();
    assert_eq!(reason(&err), "absent");
    assert!(r
        .call(ops::EMBED_REQUEST_REMOVE, json!({"model": "nope"}))
        .is_err());
}

#[test]
fn refresh_and_cancel_are_free_and_end_at_once() {
    let (r, _tmp) = rig("free");
    let reply = r.call(ops::EMBED_REQUEST_REFRESH, json!({})).unwrap();
    assert_eq!(reply, json!({"free": true, "state": "applied"}));
    assert_eq!(r.refreshes.load(Ordering::SeqCst), 1);
    let err = r
        .call(ops::EMBED_REQUEST_CANCEL, json!({"model": model()}))
        .unwrap_err();
    assert_eq!(reason(&err), "not_running");
    r.status.lock().unwrap()["fetch"] = json!([{"model": model(), "state": "downloading"}]);
    let reply = r
        .call(ops::EMBED_REQUEST_CANCEL, json!({"model": model()}))
        .unwrap();
    assert_eq!(
        (reply["free"].clone(), reply["state"].clone()),
        (json!(true), json!("applied"))
    );
    assert_eq!(reply["cancelled"], true);
    assert_eq!(*r.cancels.lock().unwrap(), vec![model()]);
    r.status.lock().unwrap()["state"] = json!("off");
    let err = r.call(ops::EMBED_REQUEST_REFRESH, json!({})).unwrap_err();
    assert_eq!(reason(&err), "semantic_off");
    assert_eq!(r.refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(r.cards(), 0);
}

#[test]
fn an_unverified_shell_is_refused_where_it_would_act() {
    let (r, _tmp) = rig_as("shell", shell("exe:12345"));
    r.status.lock().unwrap()["fetch"] = json!([{"model": model(), "state": "downloading"}]);
    for (op, args) in [
        (ops::EMBED_REQUEST_SETTINGS, json!({"on": false})),
        (ops::EMBED_REQUEST_SETTINGS, json!({"range": "all"})),
        (ops::EMBED_REQUEST_REMOVE, json!({"model": model()})),
        (ops::EMBED_REQUEST_REFRESH, json!({})),
        (ops::EMBED_REQUEST_CANCEL, json!({"model": model()})),
    ] {
        let err = r.call(op, args).unwrap_err();
        assert_eq!(reason(&err), "no_session", "{op}");
    }
    assert_eq!((r.cards(), r.writes()), (0, 0));
    assert_eq!(r.refreshes.load(Ordering::SeqCst), 0);
    assert!(r.cancels.lock().unwrap().is_empty());
}

#[path = "embed_asks_review_tests.rs"]
mod review;
