use super::*;
use notchling_engine::delegate::pool;
use notchling_engine::limits::usage::NamedWindow;

const LIMIT: &str = "Claude AI usage limit reached|1800086400";

fn finish_with(s: &Setup, job: &str, error: &str, now: f64) {
    s.ops
        .done(
            &json!({"job": job, "ok": false, "error": error}),
            Some(CLI),
            now,
        )
        .unwrap();
}

fn limited(tag: &str) -> Setup {
    let s = setup(tag, vec![lane("a"), lane("b")], &["a", "b"]);
    let first = s.account(json!({}), T0);
    assert_eq!(first["id"], "b");
    finish_with(&s, first["job"].as_str().unwrap(), LIMIT, T0 + 5.0);
    s
}

#[test]
fn a_limit_error_is_stored_and_the_next_pick_goes_to_another_account() {
    let s = limited("limit-hit");
    let hits = s.ops.quota.hits(T0 + 6.0);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].account, "b");
    assert_eq!(hits[0].quota.out.pool, "Claude Code");
    assert!(hits[0].quota.out.resets_at.unwrap() > T0);
    let stored = DelegateQuota::open(&s.dir, Tool::Claude);
    assert_eq!(stored.hits(T0 + 6.0).len(), 1);
    let again = s.account(json!({}), T0 + 10.0);
    assert_eq!(again["id"], "a");
}

#[test]
fn an_error_without_a_limit_stores_nothing() {
    let s = setup("no-limit", vec![lane("a"), lane("b")], &["a", "b"]);
    let job = s.job(json!({}), T0);
    finish_with(&s, &job, "The job did not run.", T0 + 5.0);
    assert!(s.ops.quota.hits(T0 + 6.0).is_empty());
}

#[test]
fn every_account_out_refuses_with_limit_reached() {
    let s = limited("all-out");
    let second = s.account(json!({}), T0 + 10.0);
    assert_eq!(second["id"], "a");
    finish_with(&s, second["job"].as_str().unwrap(), LIMIT, T0 + 15.0);
    let reply = s.account(json!({}), T0 + 20.0);
    assert_eq!(reply["refused"]["code"], "limit_reached");
    let message = reply["refused"]["message"].as_str().unwrap();
    assert!(message.contains("at its limit"), "{message}");
    assert!(reply["refused"]["resetsAt"].as_f64().unwrap() > T0);
}

#[test]
fn a_named_account_that_is_out_still_runs() {
    let s = limited("named-out");
    let reply = s.account(json!({"account": "b"}), T0 + 10.0);
    assert_eq!(reply["id"], "b");
}

#[test]
fn a_later_usage_reading_with_room_clears_the_hit() {
    let s = limited("cleared");
    assert_eq!(s.account(json!({}), T0 + 10.0)["id"], "a");
    *s.fake.fetched.lock().unwrap() = T0 + 100.0;
    let reply = s.account(json!({}), T0 + 110.0);
    assert_eq!(reply["id"], "b");
    assert!(s.ops.quota.hits(T0 + 111.0).is_empty());
}

#[path = "claude_late_tests.rs"]
mod late;

#[path = "claude_ops_choice_tests.rs"]
mod choice;

const AFTER_RESET: f64 = 1_800_007_200.0;

fn paused_b(tag: &str, enabled: &[&str]) -> Setup {
    let s = setup(tag, vec![lane("a"), lane("b")], enabled);
    *s.fake.session_of_b.lock().unwrap() = 100.0;
    s.fake.paused.lock().unwrap().push("b".into());
    s
}

#[test]
fn a_paused_account_is_picked_again_once_its_full_window_has_reset() {
    let s = paused_b("paused-reset", &["a", "b"]);
    let row = s
        .ops
        .pool(AFTER_RESET)
        .into_iter()
        .find(|row| row.id == "b")
        .unwrap();
    assert_eq!((row.session, row.week), (Some(0.0), Some(0.0)));
    assert_eq!(row.resets_at, None);
    assert!(!row.signed_out);
    assert_eq!(s.account(json!({}), AFTER_RESET)["id"], "b");
}

#[test]
fn a_paused_account_keeps_a_window_that_has_not_reset() {
    let s = paused_b("paused-full", &["a", "b"]);
    assert_eq!(s.account(json!({}), T0 + 100.0)["id"], "a");
}

#[test]
fn a_passed_reset_counts_for_an_account_that_is_being_read_too() {
    let s = paused_b("read-full", &["a", "b"]);
    s.fake.paused.lock().unwrap().clear();
    assert_eq!(s.account(json!({}), AFTER_RESET)["id"], "b");
}

const SIGNED_OUT: [&str; 4] = [
    "Not logged in · Please run /login",
    "Please run /login · API Error: 401 {\"type\":\"error\",\"error\":{\"type\":\"authentication_error\"}}",
    "Invalid API key · Please run /login",
    "Failed to authenticate. API Error: 401 {\"type\":\"error\",\"error\":{\"type\":\"authentication_error\"}}",
];

fn ended_with(tag: &str, error: &str) -> Setup {
    let s = setup(tag, vec![lane("a"), lane("b")], &["a", "b"]);
    let first = s.account(json!({}), T0);
    assert_eq!(first["id"], "b");
    finish_with(&s, first["job"].as_str().unwrap(), error, T0 + 5.0);
    s
}

#[test]
fn a_paused_account_whose_renewal_failed_is_not_picked_while_another_has_room() {
    let s = paused_b("paused-failed", &["a", "b"]);
    s.fake.failed.lock().unwrap().push("b".into());
    assert_eq!(s.account(json!({}), AFTER_RESET)["id"], "a");
    let only = paused_b("paused-failed-only", &["b"]);
    only.fake.failed.lock().unwrap().push("b".into());
    let reply = only.account(json!({}), AFTER_RESET);
    assert_eq!(reply["id"], Value::Null, "{reply}");
    assert_eq!(reply["refused"]["code"], "signed_out", "{reply}");
    let message = reply["refused"]["message"].as_str().unwrap();
    assert!(message.starts_with("b@x.com is signed out"), "{message}");
}

#[test]
fn a_helper_whose_lane_cannot_be_opened_gets_no_second_job() {
    let s = setup("lane-unopenable", vec![], &["a", "b"]);
    s.fake.unread_b.store(true, Ordering::SeqCst);
    s.fake.unopenable.lock().unwrap().push("b".into());
    assert!(s.ops.account(&json!({}), Some(CLI), T0).is_err());
    assert_eq!(s.account(json!({}), T0 + 10.0)["id"], "a");
}

#[test]
fn a_lane_refused_because_accounts_are_off_marks_no_account() {
    let s = setup("lane-accounts-off", vec![], &["a", "b"]);
    s.fake.unread_b.store(true, Ordering::SeqCst);
    s.fake.unopenable.lock().unwrap().push("b".into());
    s.fake.acting.store(false, Ordering::SeqCst);
    assert!(s.ops.account(&json!({}), Some(CLI), T0).is_err());
    assert!(s.fake.failed.lock().unwrap().is_empty());
}

#[test]
fn a_failed_login_gets_no_job_when_the_others_are_at_their_limit_and_the_reply_says_until_when() {
    let s = ended_with("dead-and-out", SIGNED_OUT[0]);
    let second = s.account(json!({}), T0 + 10.0);
    assert_eq!(second["id"], "a");
    finish_with(&s, second["job"].as_str().unwrap(), LIMIT, T0 + 15.0);
    let reply = s.account(json!({}), T0 + 20.0);
    assert_eq!(reply["id"], Value::Null, "{reply}");
    assert_eq!(reply["refused"]["code"], "limit_reached", "{reply}");
    let until = Refusal::AllOut {
        earliest: Some(1_800_086_400.0),
        more: false,
    };
    assert_eq!(reply["refused"]["message"], until.message(), "{reply}");
}

#[test]
fn an_account_with_no_reading_ranks_before_the_main_account_when_it_is_not_paused() {
    let s = setup("unread-not-paused", vec![lane("b")], &["a", "b"]);
    s.fake.unread_b.store(true, Ordering::SeqCst);
    let accounts = s.ops.pool(T0);
    let best = pool::rank(Tool::Claude, "", &accounts, None, true, T0).best;
    assert_eq!(best.map(|seat| seat.id).as_deref(), Some("b"));
}

#[test]
fn a_403_that_asks_for_a_sign_in_moves_the_next_pick_elsewhere() {
    let errors = [
        "Please run /login · API Error: 403 {\"type\":\"error\",\"error\":{\"type\":\"permission_error\"}}",
        "Failed to authenticate. API Error: 403 OAuth token has been revoked.",
    ];
    for (n, error) in errors.iter().enumerate() {
        let s = ended_with(&format!("forbidden-{n}"), error);
        assert_eq!(s.account(json!({}), T0 + 10.0)["id"], "a", "{error}");
    }
}

#[test]
fn a_sign_in_line_on_stderr_alone_keeps_the_account() {
    let s = setup("stderr-only", vec![lane("a"), lane("b")], &["a", "b"]);
    let first = s.account(json!({}), T0);
    assert_eq!(first["id"], "b");
    let error = "MCP server: Error: not logged in";
    s.ops
        .done(
            &json!({"job": first["job"], "ok": false, "error": error, "stderr": true}),
            Some(CLI),
            T0 + 5.0,
        )
        .unwrap();
    assert_eq!(s.account(json!({}), T0 + 10.0)["id"], "b");
}

#[test]
fn a_job_that_ends_asking_for_a_sign_in_moves_the_next_pick_elsewhere() {
    for (n, error) in SIGNED_OUT.iter().enumerate() {
        let s = ended_with(&format!("sign-in-{n}"), error);
        assert_eq!(s.account(json!({}), T0 + 10.0)["id"], "a", "{error}");
    }
}

#[test]
fn an_error_that_is_not_about_signing_in_keeps_the_account() {
    let errors = [
        "Failed to authenticate. API Error: 403 Attention Required! | Cloudflare",
        "Needs a command it may not run: curl https://example.invalid/login",
        "Credit balance is too low",
        "Claude Code exited with code 1.",
        "API Error: 403 {\"type\":\"error\",\"error\":{\"type\":\"authentication_error\"}}",
    ];
    for (n, error) in errors.iter().enumerate() {
        let s = ended_with(&format!("other-error-{n}"), error);
        assert_eq!(s.account(json!({}), T0 + 10.0)["id"], "b", "{error}");
    }
}

#[test]
fn a_later_good_job_offers_the_account_again() {
    let s = ended_with("good-job", SIGNED_OUT[0]);
    assert_eq!(s.account(json!({}), T0 + 10.0)["id"], "a");
    let named = s.account(json!({"account": "b"}), T0 + 20.0);
    s.ops
        .done(
            &json!({"job": named["job"], "ok": true}),
            Some(CLI),
            T0 + 30.0,
        )
        .unwrap();
    assert_eq!(s.account(json!({}), T0 + 40.0)["id"], "b");
}

#[test]
fn a_paused_account_never_read_ranks_before_the_main_account_in_use() {
    let s = setup("unread-before-main", vec![lane("b")], &["a", "b"]);
    s.fake.unread_b.store(true, Ordering::SeqCst);
    s.fake.paused.lock().unwrap().push("b".into());
    let accounts = s.ops.pool(T0);
    let best = pool::rank(Tool::Claude, "", &accounts, None, true, T0).best;
    assert_eq!(best.map(|seat| seat.id).as_deref(), Some("b"));
}

#[test]
fn a_paused_account_with_no_reading_is_picked_after_those_with_known_room() {
    let mut fake = Fake::new(vec![lane("a"), lane("b")]);
    fake.active = "c";
    fake.unread_b.store(true, Ordering::SeqCst);
    fake.paused.lock().unwrap().push("b".into());
    let pick = |enabled: &[&str]| picked(choose(&fake, &on(enabled), &Request::Auto, None, &[])).0;
    assert_eq!(pick(&["b", "a"]), "a");
    assert_eq!(pick(&["b"]), "b");
}

#[test]
fn an_account_that_needs_a_sign_in_is_never_picked_even_when_paused() {
    let s = paused_b("paused-signed-out", &["c"]);
    s.fake.paused.lock().unwrap().push("c".into());
    let reply = s.account(json!({}), AFTER_RESET);
    assert_eq!(reply["id"], Value::Null, "{reply}");
    assert!(reply["refused"]["code"].is_string(), "{reply}");
}

impl Fake {
    pub(super) fn models_of(&self, id: &str) -> Vec<NamedWindow> {
        self.opus_of_b
            .lock()
            .unwrap()
            .filter(|_| id == "b")
            .and_then(window)
            .map(|window| NamedWindow {
                name: "Opus".into(),
                window,
            })
            .into_iter()
            .collect()
    }
}

fn claimed(s: &Setup, args: Value) -> Value {
    let reply = s.account(args, T0);
    if let Some(job) = reply["job"].as_str() {
        finish_with(s, job, "The job did not run.", T0 + 1.0);
    }
    reply
}

#[test]
fn a_bot_claim_keeps_the_bot_caps_and_the_users_own_job_keeps_its_own() {
    let s = setup("bot-caps", vec![lane("a"), lane("b")], &["a", "b"]);
    *s.fake.session_of_b.lock().unwrap() = 65.0;
    let own = claimed(&s, json!({}));
    assert_eq!(own["id"], "b", "{own}");
    let bot = claimed(&s, json!({"bot": true}));
    assert_eq!(bot["id"], Value::Null, "{bot}");
    assert_eq!(bot["refused"]["code"], "limit_reached", "{bot}");
}

#[test]
fn a_bot_that_names_an_account_is_held_to_the_bot_caps_too() {
    let s = setup("bot-named", vec![lane("a"), lane("b")], &["a", "b"]);
    *s.fake.session_of_b.lock().unwrap() = 65.0;
    let own = claimed(&s, json!({"account": "b"}));
    assert_eq!(own["id"], "b", "{own}");
    let bot = claimed(&s, json!({"account": "b", "bot": true}));
    assert_eq!(bot["id"], Value::Null, "{bot}");
    assert_eq!(bot["refused"]["code"], "limit_reached", "{bot}");
}

#[test]
fn a_models_own_week_counts_for_that_model_and_for_a_job_that_names_none() {
    let s = setup("model-week", vec![lane("a"), lane("b")], &["a", "b"]);
    *s.fake.opus_of_b.lock().unwrap() = Some(90.0);
    let other = claimed(&s, json!({"model": "sonnet"}));
    assert_eq!(other["id"], "b", "{other}");
    let unnamed = claimed(&s, json!({}));
    assert_eq!(unnamed["id"], "a", "{unnamed}");
    let own = claimed(&s, json!({"model": "claude-opus-5-6"}));
    assert_eq!(own["id"], "a", "{own}");
}

#[test]
fn a_tie_goes_to_the_same_account_in_the_suggestion_and_in_the_claim() {
    for enabled in [["a", "b"], ["b", "a"]] {
        let s = setup("tie", vec![lane("a"), lane("b")], &enabled);
        let mut level = Fake::new(vec![lane("a"), lane("b")]);
        level.active = "c";
        *level.session_of_b.lock().unwrap() = 10.0;
        *level.opus_of_b.lock().unwrap() = Some(70.0);
        s.ops.set_source(Arc::new(level));
        let rows = s.ops.pool_asked_from(None, T0);
        let opus = "claude-opus-5-6";
        let (_, said) = pool::settle(Tool::Claude, opus, &rows, quota::Verdict::Room, T0);
        let claim = claimed(&s, json!({"model": opus}));
        assert_eq!(claim["id"], enabled[0], "{claim}");
        assert_eq!(said.map(|seat| seat.id).as_deref(), Some(enabled[0]));
    }
}

#[test]
fn the_pool_marks_the_row_of_the_account_that_asks() {
    let s = setup("asking", vec![lane("a"), lane("b")], &["a", "b"]);
    let asking = |dir: Option<&str>| -> Vec<String> {
        let rows = s.ops.pool_asked_from(dir, T0).into_iter();
        rows.filter(|row| row.asking).map(|row| row.id).collect()
    };
    assert_eq!(asking(Some(&lane("b").path)), ["b"]);
    assert_eq!(asking(None), ["a"]);
}
