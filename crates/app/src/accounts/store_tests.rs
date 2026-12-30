use super::*;
use crate::switches::ACCOUNTS_OFF;
use notchling_local_api::{ApiError, ErrorCode};
use serde_json::json;
use std::sync::Arc;

type Calls = Arc<Mutex<Vec<(String, Value)>>>;
type Script = Box<dyn Fn(&str, &Value) -> Result<Value, ClientError> + Send + Sync>;

struct Fake {
    calls: Calls,
    answer: Script,
}

impl Transport for Fake {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        self.calls
            .lock()
            .unwrap()
            .push((op.to_owned(), args.clone()));
        (self.answer)(op, &args)
    }
}

fn fake(
    answer: impl Fn(&str, &Value) -> Result<Value, ClientError> + Send + Sync + 'static,
) -> (Accounts, Calls) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let store = Accounts::over(Box::new(Fake {
        calls: calls.clone(),
        answer: Box::new(answer),
    }));
    (store, calls)
}

fn sent(calls: &Calls) -> Vec<String> {
    calls.lock().unwrap().iter().map(|c| c.0.clone()).collect()
}

fn daemon(on: bool) -> impl Fn(&str, &Value) -> Result<Value, ClientError> + Send + Sync {
    move |op, args| match op {
        "accounts.list" => Ok(
            json!({"on": on, "active": if on { Some("a1") } else { None },
            "accounts": [{"id": "a1", "email": "me@example.com", "plan": "Max 20x", "needsLogin": false},
                         {"id": "a2", "email": "ops@example.com", "lane": "night"}]}),
        ),
        "lanes.list" => Ok(
            json!({"lanes": [{"name": "night", "path": "/h/.claude-lanes/night",
            "accountID": "a2", "email": "ops@example.com"}]}),
        ),
        "providers.list" => Ok(json!({"accounts_on": on, "providers": [
            {"id": "codex", "title": "Codex", "capabilities": ["addAccount", "usage"], "available": true,
             "state": {"accounts": [{"id": "u:a", "email": "me@example.com", "plan": "Plus"}],
                       "active_id": if on { Some("u:a") } else { None }}}]})),
        "providers.usage" => Ok(
            json!({"provider": "codex", "reports": {"u:a": {"fetched": 1.0,
            "groups": [{"name": "Codex", "bars": [{"label": "5h", "kind": "session", "percent": 41.0,
            "resets_at": null}]}]}}}),
        ),
        "limits.status" => Ok(json!({"accounts_on": on, "watching": on, "switch_at": 95,
            "providers": [{"id": "claude", "label": "Claude Code", "mode": "notify", "modes": [],
            "active": "me@example.com", "windows": [{"name": "5-hour", "percent": 41.0}]}]})),
        "limits.usage" => Ok(json!({"accounts_on": on,
            "reports": {"a1": {"fetched": 2.0, "groups": [{"name": null, "bars": [
                {"label": "5 hours", "kind": "session", "percent": 12.0, "resets_at": null}]}]}},
            "errors": {"a2": "The saved login has expired. Add the account again to sign in."}})),
        "cost.summary" => Ok(
            json!({"range": args["range"], "scanned": 1.0, "scanning": false,
            "summary": {"days": [], "today": 1.5, "week": 9.0, "month": 31.0, "models": [],
                        "model_detail": [], "projects": [], "accounts": [], "channels": [],
                        "channel_tokens": {}}}),
        ),
        _ if !on => Err(ClientError::Api(ApiError::new(
            ErrorCode::Forbidden,
            ACCOUNTS_OFF,
        ))),
        "accounts.switch" if args["id"] == "a2" => Ok(json!({"on": true, "active": "a2",
            "accounts": [{"id": "a2", "email": "ops@example.com"},
                         {"id": "a1", "email": "me@example.com", "lane": "night"}],
            "laneMoved": {"lane": "night", "from": "a2", "to": "a1"},
            "lanes": [{"name": "night", "path": "/h/.claude-lanes/night",
                       "accountID": "a1", "email": "me@example.com"}]})),
        "accounts.switch" | "accounts.remove" => Ok(json!({"on": true, "active": args["id"],
            "accounts": [{"id": args["id"], "email": "x@example.com"}]})),
        "accounts.login" => Ok(json!({"account": args["account"], "message": "x",
            "state": if args["cancel"] == true { "failed" } else { "sign_in" }})),
        "accounts.add.begin" => Ok(json!({"login": "l1", "url": "https://claude.ai/login"})),
        "accounts.add.finish" => Ok(json!({"login": "l1",
            "state": if args["cancel"] == true { "cancelled" } else { "added" },
            "account": {"id": "a3", "email": "new@example.com"}})),
        "accounts.move_all" => Ok(json!({"plan": {"jobs": ["j1"], "closeLane": "night",
            "switchMain": true, "signedOut": []}})),
        "providers.switch" => Ok(if args["confirm"] == true {
            json!({"state": "switched"})
        } else {
            json!({"state": "needs_confirmation", "confirmation": {"title": "Switch Codex to x?",
                   "message": "The ChatGPT app quits.", "button": "Switch"}})
        }),
        "providers.add.begin" => Ok(json!({"state": "waiting", "sign_in_url": "https://x"})),
        "providers.add.cancel" => Ok(json!({"cancelled": true})),
        "providers.remove" => Ok(json!({"removed": true})),
        other => Err(ClientError::Api(ApiError::bad_request(format!(
            "unknown {other}"
        )))),
    }
}

#[test]
fn a_refresh_reads_every_list_and_the_limits_only_with_the_switch_on() {
    let (store, calls) = fake(daemon(true));
    assert!(store.is_live());
    store.refresh(&Switches::all_on());
    assert_eq!(
        sent(&calls),
        [
            "accounts.list",
            "lanes.list",
            "providers.list",
            "limits.status",
            "providers.usage",
            "limits.usage"
        ]
    );
    assert_eq!(calls.lock().unwrap()[0].1, json!({"sync": true}));
    let s = store.snapshot();
    assert!(s.attached);
    assert_eq!(s.claude.active.as_deref(), Some("a1"));
    assert_eq!(s.claude.accounts.len(), 2);
    assert_eq!(s.lanes[0].name, "night");
    assert_eq!(s.providers.providers[0].id, "codex");
    assert_eq!(s.usage["codex"]["u:a"].groups[0].bars[0].percent, 41.0);
    assert_eq!(s.claude_usage.reports["a1"].groups[0].bars[0].percent, 12.0);
    assert!(s.claude_usage.errors["a2"].contains("expired"));
    assert_eq!(s.limits.providers[0].windows[0].percent, 41.0);
    assert_eq!(s.error, None);

    let (store, calls) = fake(daemon(false));
    store.refresh(&Switches::all_off());
    assert_eq!(
        sent(&calls),
        [
            "accounts.list",
            "lanes.list",
            "providers.list",
            "limits.status"
        ]
    );
    assert_eq!(calls.lock().unwrap()[0].1, json!({"sync": false}));
    let s = store.snapshot();
    assert!(s.attached && !s.claude.on && s.claude.active.is_none());
    assert_eq!(s.claude.accounts.len(), 2, "the saved names still list");
    assert!(s.usage.is_empty());
}

#[test]
fn log_in_and_its_cancel_name_the_account_and_show_where_the_run_is() {
    let (store, calls) = fake(daemon(true));
    let on = Switches::all_on();
    store.login_claude(&on, "a2").unwrap();
    assert!(store.snapshot().claude.logins["a2"].at_page());
    store.cancel_login_claude(&on, "a2").unwrap();
    assert!(!store.snapshot().claude.logins["a2"].running());
    let calls = calls.lock().unwrap();
    let args: Vec<&Value> = calls.iter().map(|(_, args)| args).collect();
    assert_eq!(
        args,
        [
            &json!({"account": "a2"}),
            &json!({"account": "a2", "cancel": true})
        ]
    );
}

#[test]
fn a_cancel_that_answers_before_the_run_ended_does_not_bring_it_back() {
    let (store, _calls) =
        fake(|_, args| Ok(json!({"account": args["account"], "state": "sign_in", "message": "x"})));
    let on = Switches::all_on();
    store.cancel_login_claude(&on, "a2").unwrap();
    assert!(store.snapshot().claude.logins.is_empty());
}

#[test]
fn nothing_but_the_lists_is_sent_while_the_switch_is_off() {
    let (store, calls) = fake(daemon(false));
    let off = Switches::all_off();
    assert_eq!(store.switch_claude(&off, "a2").unwrap_err(), ACCOUNTS_OFF);
    assert_eq!(store.begin_add_claude(&off).unwrap_err(), ACCOUNTS_OFF);
    assert_eq!(
        store
            .switch_provider(&off, "codex", "u:a", false)
            .unwrap_err(),
        ACCOUNTS_OFF
    );
    assert_eq!(store.move_all_plan(&off, None).unwrap_err(), ACCOUNTS_OFF);
    assert!(calls.lock().unwrap().is_empty(), "refused here, unsent");
    let detached = Switches::detached();
    assert_eq!(
        store.remove_claude(&detached, "a1").unwrap_err(),
        crate::acting::DETACHED_MESSAGE
    );
    assert!(store.snapshot().error.is_none());
}

#[test]
fn with_the_switch_on_the_actions_go_out_and_their_replies_land_in_the_snapshot() {
    let (store, calls) = fake(daemon(true));
    let on = Switches::all_on();
    store.switch_claude(&on, "a2").unwrap();
    assert_eq!(store.snapshot().claude.active.as_deref(), Some("a2"));
    let swapped = store.snapshot();
    assert_eq!(swapped.lanes[0].account_id.as_deref(), Some("a1"));
    assert_eq!(swapped.claude.accounts[1].lane.as_deref(), Some("night"));
    let url = store.begin_add_claude(&on).unwrap();
    assert_eq!(url, "https://claude.ai/login");
    assert_eq!(store.snapshot().add.unwrap().state, "waiting");
    store.poll_add_claude(&on, false).unwrap();
    let add = store.snapshot().add.unwrap();
    assert_eq!(
        (add.state.as_str(), add.email.as_deref()),
        ("added", Some("new@example.com"))
    );
    store.clear_add();
    assert!(store.snapshot().add.is_none());
    store.poll_add_claude(&on, false).unwrap();
    let plan = store.move_all_plan(&on, Some("a2")).unwrap();
    assert_eq!((plan.jobs, plan.close_lane.as_deref()), (1, Some("night")));
    assert_eq!(
        calls.lock().unwrap().last().unwrap().1,
        json!({"target": "a2", "dryRun": true})
    );
    let asked = store.switch_provider(&on, "codex", "u:a", false).unwrap();
    assert!(matches!(asked, Outcome::NeedsConfirmation { ref button, .. } if button == "Switch"));
    let done = store.switch_provider(&on, "codex", "u:a", true).unwrap();
    assert_eq!(
        done,
        Outcome::Done {
            state: "switched".into(),
            sign_in_url: None
        }
    );
    let adding = store.add_provider(&on, "codex", false).unwrap();
    assert!(matches!(adding, Outcome::Done { ref state, .. } if state == "waiting"));
    store.cancel_add_provider(&on, "codex").unwrap();
    store.remove_provider(&on, "codex", "u:a").unwrap();
    store.refresh_usage(&on, "codex").unwrap();
    assert!(store.snapshot().usage.contains_key("codex"));
    store.refresh_cost("7");
    let cost = store.snapshot().cost.unwrap();
    assert_eq!((cost.range.as_str(), cost.summary.week), ("7", 9.0));
}

#[test]
fn a_refusal_is_kept_as_the_error_and_a_lost_daemon_detaches() {
    let (store, _) = fake(|op, _| match op {
        "accounts.list" => Ok(json!({"on": true, "accounts": []})),
        "lanes.list" | "providers.list" | "limits.status" => {
            Err(ClientError::Api(ApiError::bad_request("no")))
        }
        _ => Err(ClientError::Api(ApiError::new(
            ErrorCode::Failed,
            "that account is in a lane",
        ))),
    });
    store.refresh(&Switches::all_on());
    assert!(store.snapshot().attached, "a refusal is still an answer");
    let err = store.switch_claude(&Switches::all_on(), "a1").unwrap_err();
    assert_eq!(err, "that account is in a lane");
    assert_eq!(
        store.snapshot().error.as_deref(),
        Some("that account is in a lane")
    );

    let (gone, _) = fake(|_, _| Err(ClientError::Closed));
    gone.refresh(&Switches::all_on());
    assert!(!gone.snapshot().attached);
    assert!(gone.switch_claude(&Switches::all_on(), "a1").is_err());
    let fixed = Accounts::fixed(Snapshot::default());
    assert!(!fixed.is_live());
    fixed.refresh(&Switches::all_on());
    assert!(fixed.begin_add_claude(&Switches::all_on()).is_err());
}

#[test]
fn the_live_login_is_synced_at_most_every_30_seconds_and_usage_with_it() {
    let (store, calls) = fake(daemon(true));
    let on = Switches::all_on();
    store.refresh_at(&on, 1_000.0);
    let syncs = |c: &Calls| {
        c.lock()
            .unwrap()
            .iter()
            .filter(|(op, a)| op.ends_with(".list") && a.get("sync") == Some(&json!(true)))
            .count()
    };
    let usage = |c: &Calls| sent(c).iter().filter(|o| *o == "providers.usage").count();
    assert_eq!((syncs(&calls), usage(&calls)), (2, 1));
    store.refresh_at(&on, 1_001.0);
    store.refresh_at(&on, 1_029.0);
    assert_eq!((syncs(&calls), usage(&calls)), (2, 1));
    assert_eq!(
        calls.lock().unwrap()[6].1,
        json!({"sync": false}),
        "accounts.list without sync"
    );
    assert_eq!(store.snapshot().usage["codex"]["u:a"].groups.len(), 1);
    store.refresh_at(&on, 1_030.0);
    assert_eq!((syncs(&calls), usage(&calls)), (4, 2));
}

fn log(calls: &Calls) -> Vec<String> {
    calls
        .lock()
        .unwrap()
        .iter()
        .map(|(op, args)| format!("{op} {args}"))
        .collect()
}

#[test]
fn the_refresh_button_reads_every_providers_limits_afresh_whatever_the_throttle_says() {
    let (store, calls) = fake(daemon(true));
    let on = Switches::all_on();
    store.refresh_at(&on, 1_000.0);
    calls.lock().unwrap().clear();
    store.refresh_at(&on, 1_001.0);
    assert!(
        !log(&calls).iter().any(|c| c.contains("\"refresh\":true")),
        "{:?}",
        log(&calls)
    );
    calls.lock().unwrap().clear();
    store.refresh_all_at(&on, 1_002.0);
    assert_eq!(
        log(&calls),
        [
            r#"providers.usage {"provider":"codex","refresh":true}"#,
            r#"limits.usage {"refresh":true}"#,
            r#"accounts.list {"sync":true}"#,
            "lanes.list {}",
            r#"providers.list {"sync":true}"#,
            "limits.status {}",
        ]
    );
    let s = store.snapshot();
    assert_eq!(s.usage["codex"]["u:a"].groups[0].bars[0].percent, 41.0);
    assert_eq!(s.claude_usage.reports["a1"].groups[0].bars[0].percent, 12.0);
    calls.lock().unwrap().clear();
    store.refresh_at(&on, 1_020.0);
    assert!(!log(&calls).iter().any(|c| c.contains("\"sync\":true")));
}

#[test]
fn a_forced_refresh_asks_again_while_the_daemon_is_still_reading_and_never_forces_twice() {
    use std::sync::atomic::{AtomicU32, Ordering};
    let busy = Arc::new(AtomicU32::new(2));
    let inner = daemon(true);
    let b = busy.clone();
    let (store, calls) = fake(move |op, args| {
        let mut reply = inner(op, args)?;
        if op == "limits.usage"
            && b.load(Ordering::SeqCst) > 0
            && b.fetch_sub(1, Ordering::SeqCst) > 1
        {
            reply["refreshing"] = json!(true);
        }
        Ok(reply)
    });
    let store = store.with_settle_every(Duration::ZERO);
    store.refresh_all_at(&Switches::all_on(), 1_000.0);
    let usage_asks: Vec<String> = log(&calls)
        .into_iter()
        .filter(|c| c.starts_with("limits.usage"))
        .collect();
    assert_eq!(
        usage_asks,
        [
            r#"limits.usage {"refresh":true}"#,
            r#"limits.usage {"refresh":false}"#
        ],
        "the second reply said done, so it stopped asking"
    );
}

#[test]
fn a_refresh_asked_while_another_runs_keeps_being_forced_when_it_runs_after() {
    use std::sync::mpsc;
    let (entered_tx, entered_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let gate = Mutex::new(Some((entered_tx, release_rx)));
    let inner = daemon(true);
    let (store, calls) = fake(move |op, args| {
        if op == "accounts.list" {
            let taken = gate.lock().unwrap().take();
            if let Some((entered, release)) = taken {
                entered.send(()).unwrap();
                release.recv().unwrap();
            }
        }
        inner(op, args)
    });
    let store = Arc::new(store);
    let first = {
        let store = store.clone();
        std::thread::spawn(move || store.refresh_at(&Switches::all_on(), 0.0))
    };
    entered_rx.recv().unwrap();
    store.refresh_at(&Switches::all_on(), 1.0);
    store.refresh_all_at(&Switches::all_on(), 2.0);
    store.refresh_at(&Switches::all_on(), 3.0);
    release_tx.send(()).unwrap();
    first.join().unwrap();
    let forced = log(&calls)
        .iter()
        .filter(|c| c.as_str() == r#"limits.usage {"refresh":true}"#)
        .count();
    assert_eq!(forced, 1, "the one run after is the forced one, once");
    let lists = sent(&calls)
        .iter()
        .filter(|o| *o == "accounts.list")
        .count();
    assert_eq!(lists, 2);
}

#[test]
fn refreshes_never_overlap_and_one_asked_meanwhile_runs_once_after() {
    use std::sync::mpsc;
    let (entered_tx, entered_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let gate = Mutex::new(Some((entered_tx, release_rx)));
    let inner = daemon(true);
    let (store, calls) = fake(move |op, args| {
        if op == "accounts.list" {
            let taken = gate.lock().unwrap().take();
            if let Some((entered, release)) = taken {
                entered.send(()).unwrap();
                release.recv().unwrap();
            }
        }
        inner(op, args)
    });
    let store = Arc::new(store);
    let first = {
        let store = store.clone();
        std::thread::spawn(move || store.refresh_at(&Switches::all_on(), 0.0))
    };
    entered_rx.recv().unwrap();
    store.refresh_at(&Switches::all_on(), 1.0);
    store.refresh_at(&Switches::all_on(), 2.0);
    store.refresh_at(&Switches::all_on(), 3.0);
    let lists = |c: &Calls| sent(c).iter().filter(|o| *o == "accounts.list").count();
    assert_eq!(lists(&calls), 1);
    release_tx.send(()).unwrap();
    first.join().unwrap();
    assert_eq!(lists(&calls), 2, "the ones asked meanwhile run once, after");
}

#[test]
fn one_sign_in_poll_at_a_time_and_one_that_ends_early_resets_the_row() {
    let (store, calls) = fake(daemon(true));
    let on = Switches::all_on();
    store.begin_add_claude(&on).unwrap();
    assert!(store.claim_add_poll(), "the first poller");
    assert!(
        !store.claim_add_poll(),
        "a second Add while one polls starts none"
    );
    assert!(!store.add_poll_step(&on));
    assert_eq!(store.snapshot().add.unwrap().state, "added");
    store.end_add_poll(&on);
    assert_eq!(store.snapshot().add.unwrap().state, "added", "an end stays");
    assert!(store.claim_add_poll(), "free again");
    store.end_add_poll(&on);

    store.clear_add();
    store.begin_add_claude(&on).unwrap();
    calls.lock().unwrap().clear();
    assert!(store.claim_add_poll());
    store.end_add_poll(&on);
    assert!(store.snapshot().add.is_none());
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .last()
            .map(|c| (c.0.clone(), c.1["cancel"].clone())),
        Some(("accounts.add.finish".to_owned(), json!(true)))
    );
    store.begin_add_claude(&on).unwrap();
    assert!(store.claim_add_poll());
    assert!(!store.add_poll_step(&Switches::all_off()));
    store.end_add_poll(&Switches::all_off());
    assert!(store.snapshot().add.is_none());
}

#[test]
fn a_switch_the_daemon_is_still_running_is_followed_to_its_answer() {
    let asked = Arc::new(Mutex::new(0u32));
    let polls = asked.clone();
    let (store, calls) = fake(move |op, args| match op {
        "accounts.switch" => Ok(json!({"state": "working", "ticket": 7, "op": op})),
        "accounts.result" => {
            assert_eq!(args["ticket"], 7);
            let mut n = polls.lock().unwrap();
            *n += 1;
            if *n < 2 {
                Ok(json!({"state": "working", "ticket": 7}))
            } else {
                Ok(json!({"on": true, "active": "a2",
                    "accounts": [{"id": "a2", "email": "ops@example.com"}]}))
            }
        }
        _ => Ok(json!({})),
    });
    let on = Switches::all_on();
    store.switch_claude(&on, "a2").unwrap();
    assert_eq!(store.snapshot().claude.active.as_deref(), Some("a2"));
    assert_eq!(
        sent(&calls),
        vec!["accounts.switch", "accounts.result", "accounts.result"]
    );
}

#[test]
fn a_login_still_being_renewed_is_read_again_without_forcing_until_it_is_done() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let renewing = Arc::new(AtomicBool::new(true));
    let inner = daemon(true);
    let r = renewing.clone();
    let (store, calls) = fake(move |op, args| {
        let mut reply = inner(op, args)?;
        if op == "limits.usage" && r.load(Ordering::SeqCst) {
            reply["renewals"] = json!({"a2": "renewing"});
        }
        Ok(reply)
    });
    let on = Switches::all_on();
    store.refresh_all_at(&on, 1_000.0);
    assert_eq!(
        store.snapshot().claude_usage.renewals.get("a2"),
        Some(&Renewal::Renewing)
    );
    renewing.store(false, Ordering::SeqCst);
    store.refresh_at(&on, 1_005.0);
    assert!(store.snapshot().claude_usage.renewals.is_empty());
    let forced = log(&calls)
        .into_iter()
        .filter(|c| c == r#"limits.usage {"refresh":true}"#)
        .count();
    assert_eq!(forced, 1, "only the click forces a read");
}

#[test]
fn a_late_refusal_is_the_error_shown() {
    let (store, _) = fake(|op, _| match op {
        "accounts.switch" => Ok(json!({"state": "working", "ticket": 3})),
        _ => Err(ClientError::Api(ApiError::new(
            ErrorCode::Failed,
            "No saved login for this account.",
        ))),
    });
    let e = store.switch_claude(&Switches::all_on(), "a9").unwrap_err();
    assert_eq!(e, "No saved login for this account.");
    assert_eq!(store.snapshot().error.as_deref(), Some(e.as_str()));
}

fn daemon_with_standing() -> impl Fn(&str, &Value) -> Result<Value, ClientError> + Send + Sync {
    let base = daemon(true);
    move |op, args| {
        let mut reply = base(op, args)?;
        if op == "providers.usage" {
            reply["standing"] = json!({"u:a": {"reached": "credits", "credits": null}});
        }
        Ok(reply)
    }
}

#[test]
fn a_providers_standing_lands_in_the_snapshot_by_every_path_that_reads_usage() {
    use notchling_engine::providers::usage::Reached;
    let on = Switches::all_on();
    let reached = |store: &Accounts| {
        store
            .snapshot()
            .standing
            .get("codex")
            .and_then(|m| m.get("u:a"))
            .and_then(|s| s.reached)
    };
    let (store, _) = fake(daemon_with_standing());
    store.refresh_at(&on, 1_000.0);
    assert_eq!(reached(&store), Some(Reached::Credits), "an ordinary read");
    let (store, _) = fake(daemon_with_standing());
    store.refresh_all_at(&on, 1_000.0);
    assert_eq!(
        reached(&store),
        Some(Reached::Credits),
        "the refresh button"
    );
    let (store, _) = fake(daemon_with_standing());
    store.refresh_usage(&on, "codex").unwrap();
    assert_eq!(
        reached(&store),
        Some(Reached::Credits),
        "one provider afresh"
    );
    let (store, _) = fake(daemon(true));
    store.refresh_at(&on, 1_000.0);
    assert_eq!(reached(&store), None, "a daemon with no standing says none");
    assert!(store.snapshot().standing["codex"].is_empty());
}

#[test]
fn a_standing_that_goes_away_is_forgotten_at_the_next_read() {
    let on = Switches::all_on();
    let (store, _) = fake(daemon_with_standing());
    store.refresh_at(&on, 1_000.0);
    assert!(!store.snapshot().standing["codex"].is_empty());
    let (calm, _) = fake(daemon(true));
    calm.refresh_at(&on, 1_000.0);
    calm.refresh_at(&on, 1_031.0);
    assert!(calm.snapshot().standing["codex"].is_empty());
}

#[test]
fn a_removal_the_daemon_has_not_finished_is_not_taken_for_done() {
    let (store, _) = fake(|op, args| match op {
        "providers.remove" => Ok(json!({"removed": false})),
        other => daemon(true)(other, args),
    });
    let why = store
        .remove_provider(&Switches::all_on(), "codex", "u:a")
        .unwrap_err();
    assert!(why.contains("still removing"), "{why}");
}

#[test]
fn a_good_cost_read_leaves_reconnecting_until_the_lists_are_read() {
    let answers = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let up = answers.clone();
    let answer = daemon(true);
    let (store, _) = fake(move |op, args| {
        match op == "cost.summary" || up.load(std::sync::atomic::Ordering::SeqCst) {
            true => answer(op, args),
            false => Err(ClientError::Closed),
        }
    });
    let on = Switches::all_on();
    store.refresh_at(&on, 1_000.0);
    store.refresh_cost("7");
    let read = store.snapshot();
    assert!(read.cost.is_some());
    assert!(read.lost, "no list was read yet");
    answers.store(true, std::sync::atomic::Ordering::SeqCst);
    store.refresh_at(&on, 1_001.0);
    assert!(!store.snapshot().lost);
}

#[test]
fn only_a_closed_or_missing_daemon_reads_as_reconnecting() {
    use std::io::{Error, ErrorKind};
    let lost = |error: fn() -> ClientError| {
        let (store, _) = fake(move |_, _| Err(error()));
        store.refresh_at(&Switches::all_on(), 1_000.0);
        let read = store.snapshot();
        assert!(!read.attached);
        read.lost
    };
    assert!(lost(|| ClientError::Closed));
    assert!(lost(|| ClientError::NotRunning(Error::from(
        ErrorKind::NotFound
    ))));
    assert!(lost(|| ClientError::Io(Error::from(ErrorKind::BrokenPipe))));
    assert!(!lost(|| ClientError::UntrustedServer(
        "another user".into()
    )));
    assert!(!lost(|| ClientError::Unsupported));
    assert!(!lost(|| ClientError::Io(Error::from(
        ErrorKind::PermissionDenied
    ))));
}

#[test]
fn a_lost_daemon_reads_as_reconnecting_and_never_as_no_accounts() {
    let answers = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let up = answers.clone();
    let answer = daemon(true);
    let (store, _) = fake(
        move |op, args| match up.load(std::sync::atomic::Ordering::SeqCst) {
            true => answer(op, args),
            false => Err(ClientError::Closed),
        },
    );
    let on = Switches::all_on();
    let said = |provider: &str| {
        let zone = crate::accounts::limits::Zone::UTC;
        crate::accounts::model::page(provider, &store.snapshot(), &on, false, 0.0, zone).empty
    };
    let waits = Some(notchling_locale::accounts::reconnecting());
    store.refresh_at(&on, 1_000.0);
    assert_ne!(said("claude-code"), waits);
    answers.store(false, std::sync::atomic::Ordering::SeqCst);
    store.refresh_at(&on, 1_001.0);
    assert_eq!(said("claude-code"), waits);
    assert_eq!(said("codex"), waits);
    answers.store(true, std::sync::atomic::Ordering::SeqCst);
    store.refresh_at(&on, 1_002.0);
    assert_ne!(said("claude-code"), waits);
}
