use super::*;

fn both(tag: &str) -> Setup {
    let s = setup(tag, vec![lane("a"), lane("b")], &["a", "b"]);
    *s.fake.session_of_b.lock().unwrap() = 65.0;
    s
}

#[test]
fn the_second_claim_counts_the_job_the_first_one_took() {
    let s = both("choice-two");
    let asked = json!({"account": "auto", "model": "opus", "choice": "new", "write": true});
    assert_eq!(s.account(asked.clone(), T0)["id"], "b");
    assert_eq!(s.account(asked, T0 + 1.0)["id"], "a");
}

#[test]
fn eight_claims_in_the_same_second_each_count_the_ones_before_them() {
    let s = setup("choice-eight", vec![lane("a"), lane("b")], &["a", "b"]);
    *s.fake.session_of_b.lock().unwrap() = 15.0;
    let asked = json!({"account": "auto", "model": "opus", "choice": "new", "write": true});
    let replies: Vec<Value> = (0..8).map(|_| s.account(asked.clone(), T0)).collect();
    let on = |id: &str| replies.iter().filter(|reply| reply["id"] == id).count();
    assert_eq!((on("a"), on("b")), (1, 6), "{replies:#?}");
    let refused = replies.iter().filter(|reply| reply["refused"].is_object());
    assert_eq!(refused.count(), 1, "{replies:#?}");
    assert_eq!(s.jobs().len(), 7);
}

#[test]
fn a_claim_without_the_new_choice_picks_as_before() {
    let s = both("choice-off");
    let asked = json!({"account": "auto", "model": "opus", "write": true, "urgent": true});
    assert_eq!(s.account(asked.clone(), T0)["id"], "b");
    assert_eq!(s.account(asked, T0 + 1.0)["id"], "b");
}

#[test]
fn a_job_at_its_limit_moves_to_the_other_account_as_before() {
    let s = both("choice-limit");
    let asked = json!({"model": "opus", "choice": "new"});
    let first = s.account(asked.clone(), T0);
    assert_eq!(first["id"], "b");
    let error = "Claude AI usage limit reached|1800086400";
    let done = json!({"job": first["job"], "ok": false, "error": error});
    s.ops.done(&done, Some(CLI), T0 + 5.0).unwrap();
    assert_eq!(s.account(asked, T0 + 10.0)["id"], "a");
}

#[test]
fn a_refused_claim_says_when_a_limit_starts_again() {
    let s = setup("choice-reset", vec![lane("b")], &["b"]);
    *s.fake.session_of_b.lock().unwrap() = 90.0;
    let reply = s.account(json!({"choice": "new"}), T0);
    assert_eq!(reply["refused"]["code"], "limit_reached", "{reply}");
    assert_eq!(reply["refused"]["resetsAt"], json!(1_800_003_600.0));
}

#[test]
fn the_only_account_is_not_given_to_a_second_job_it_has_no_room_for() {
    let s = setup("choice-one", vec![lane("b")], &["b"]);
    *s.fake.session_of_b.lock().unwrap() = 66.0;
    let asked = json!({"account": "auto", "model": "opus", "choice": "new", "write": true});
    assert_eq!(s.account(asked.clone(), T0)["id"], "b");
    let second = s.account(asked, T0 + 1.0);
    assert_eq!(second["refused"]["code"], "limit_reached", "{second}");
}

#[test]
fn a_claim_passes_on_that_the_job_is_urgent_and_where_the_person_chats() {
    let s = setup("choice-urgent", vec![lane("b")], &["b"]);
    let mut fake = Fake::new(vec![lane("b")]);
    fake.active = "b";
    *fake.session_of_b.lock().unwrap() = 74.9;
    s.ops.set_source(Arc::new(fake));
    let plain = claimed(&s, json!({"choice": "new"}));
    assert_eq!(plain["refused"]["code"], "limit_reached", "{plain}");
    let urgent = claimed(&s, json!({"choice": "new", "urgent": true}));
    assert_eq!(urgent["id"], "b", "{urgent}");
    let review = claimed(&s, json!({"choice": "new", "role": "review"}));
    assert_eq!(review["id"], "b", "{review}");
    let elsewhere = claimed(&s, json!({"choice": "new", "chat": "codex"}));
    assert_eq!(elsewhere["id"], "b", "{elsewhere}");
}

#[test]
fn a_refused_claim_names_the_first_time_and_is_urgent_five_hours_after_it() {
    let s = setup("choice-since", vec![lane("b")], &["b"]);
    let mut fake = Fake::new(vec![lane("b")]);
    fake.active = "b";
    *fake.session_of_b.lock().unwrap() = 74.9;
    s.ops.set_source(Arc::new(fake));
    let first = claimed(&s, json!({"choice": "new"}));
    assert_eq!(
        first["refused"]["waitingSince"],
        json!(T0 as i64),
        "{first}"
    );
    let asks = first["refused"]["ask"].as_str().unwrap();
    assert!(asks.contains(&format!("--waiting-since {T0:.0}")), "{asks}");
    let hours = |hours: f64| json!({"choice": "new", "waiting_since": T0 - hours * 3_600.0});
    let early = claimed(&s, hours(4.0));
    let since = json!(T0 as i64 - 4 * 3_600);
    assert_eq!(early["refused"]["waitingSince"], since, "{early}");
    let late = claimed(&s, hours(5.0));
    assert_eq!(late["id"], "b", "{late}");
}

#[test]
fn a_refused_claim_names_no_time_where_it_means_nothing() {
    let s = setup("choice-no-since", vec![lane("b")], &["b"]);
    *s.fake.session_of_b.lock().unwrap() = 99.0;
    let named = |args: Value| {
        let reply = s.account(args, T0);
        assert_eq!(reply["refused"]["code"], "limit_reached", "{reply}");
        reply["refused"].get("waitingSince").is_some()
    };
    assert!(named(json!({"choice": "new"})));
    assert!(!named(json!({"choice": "new", "urgent": true})));
    assert!(!named(json!({"waiting_since": T0 - 60.0})));
}

#[test]
fn a_claim_refused_because_a_job_runs_names_the_time_too() {
    let s = setup("choice-busy", vec![lane("b")], &["b"]);
    *s.fake.session_of_b.lock().unwrap() = 62.0;
    let asked = json!({"account": "auto", "model": "opus", "choice": "new", "write": true});
    assert_eq!(s.account(asked.clone(), T0)["id"], "b");
    let busy = s.account(asked, T0 + 60.0);
    let message = busy["refused"]["message"].as_str().unwrap();
    let all_busy = notchling_engine::words::delegate::pool_all_busy();
    assert!(message.contains(all_busy), "{message}");
    let since = json!(T0 as i64 + 60);
    assert_eq!(busy["refused"]["waitingSince"], since, "{busy}");
    let asks = busy["refused"]["ask"].as_str().unwrap();
    assert!(asks.contains("when a running job ends"), "{asks}");
    assert!(!asks.contains("reset"), "{asks}");
    assert!(asks.contains(&format!("--waiting-since {since}")), "{asks}");
}

#[test]
fn a_bot_refused_on_the_account_it_named_is_told_the_time_too() {
    let s = setup("choice-bot", vec![lane("b")], &["b"]);
    *s.fake.session_of_b.lock().unwrap() = 84.0;
    let asked = json!({"account": "b", "bot": true, "choice": "new"});
    let refused = s.account(asked, T0);
    assert_eq!(refused["refused"]["code"], "limit_reached", "{refused}");
    let since = json!(T0 as i64);
    assert_eq!(refused["refused"]["waitingSince"], since, "{refused}");
}

#[test]
fn a_bot_is_told_its_percents_only_by_the_choice_that_has_them() {
    let s = setup("choice-bot-words", vec![lane("b")], &["b"]);
    *s.fake.session_of_b.lock().unwrap() = 84.0;
    let said = |args: Value, key: &str| {
        let reply = s.account(args, T0);
        reply["refused"][key].as_str().unwrap().to_string()
    };
    let by_rule = json!({"account": "b", "bot": true, "choice": "new"});
    let message = said(by_rule.clone(), "message");
    assert!(!message.contains('%'), "{message}");
    assert!(message.contains("kept for your own chat"), "{message}");
    assert!(!said(by_rule, "ask").contains("reset"));
    let before = json!({"account": "b", "bot": true});
    assert!(said(before.clone(), "message").contains("bots stop at 60%"));
    assert!(said(before, "ask").contains("first reset"));
}
