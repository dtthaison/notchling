use super::*;
use std::sync::mpsc::{channel, Receiver};

const PHASES: [Phase; 7] = [
    Phase::Starting,
    Phase::Loading,
    Phase::Idle,
    Phase::Working,
    Phase::Closing { turn: true },
    Phase::Closing { turn: false },
    Phase::Gone,
];

fn timing() -> Timing {
    Timing::default()
}

fn said(rx: &Receiver<Event>) -> Vec<Change> {
    rx.try_iter().map(|(_, change)| numbered(change)).collect()
}

fn numbered(change: Change) -> Change {
    let number = |id: String| id.split('~').next().unwrap_or_default().to_string();
    match change {
        Change::PermissionGone { rpc_id, outcome } => Change::PermissionGone {
            rpc_id: number(rpc_id),
            outcome,
        },
        Change::Ask {
            rpc_id,
            question,
            options,
        } => Change::Ask {
            rpc_id: number(rpc_id),
            question,
            options,
        },
        Change::AskGone { rpc_id, answered } => Change::AskGone {
            rpc_id: number(rpc_id),
            answered,
        },
        other => other,
    }
}

fn permission_id(st: &St) -> String {
    st.permission().unwrap().rpc_text()
}

fn ask_id(st: &St) -> String {
    st.ask.as_ref().unwrap().asked.clone()
}

fn permission(rpc: i64, kinds: &[&str]) -> Permission {
    let options: Vec<Value> = kinds
        .iter()
        .map(|kind| json!({"optionId": kind, "name": kind, "kind": kind}))
        .collect();
    let params = json!({"toolCall": {"toolCallId": "t", "title": "Edit", "kind": "edit"}, "options": options});
    Permission::parse(&json!(rpc), &params).unwrap()
}

fn ask(st: &mut St, rpc: &str, now: f64) -> Vec<Reply> {
    let call = "t".into();
    st.asked(&json!(rpc), call, "Which?".into(), vec!["a".into()], now)
}

fn gone_permission(rpc: &str, outcome: &str) -> Change {
    Change::PermissionGone {
        rpc_id: rpc.into(),
        outcome: outcome.into(),
    }
}

fn gone_ask(rpc: &str, answered: bool) -> Change {
    Change::AskGone {
        rpc_id: rpc.into(),
        answered,
    }
}

fn failed(why: &str) -> Change {
    Change::TurnEnded {
        stop: None,
        error: Some(why.into()),
    }
}

fn host(phase: Phase) -> (St, Receiver<Event>) {
    let (tx, rx) = channel();
    let key = match phase {
        Phase::Starting => Key::Starting(4),
        _ => Key::Session("s".into()),
    };
    let mut st = St::new(key, 100.0, tx);
    if !matches!(phase, Phase::Starting | Phase::Loading) {
        st.loaded(100.0, &json!({}));
    }
    if phase.turn() {
        st.prompt(100.0, "go", "o", Delivery::Queue).unwrap();
        st.accepted("o");
    }
    if !phase.open() {
        st.close();
    }
    if phase == Phase::Gone {
        st.gone(None);
        st.left();
    }
    assert_eq!(st.phase(), phase);
    said(&rx);
    (st, rx)
}

#[test]
fn a_host_starts_without_a_session_and_loads_with_one() {
    let (tx, _rx) = channel();
    let starting = St::new(Key::Starting(0), 0.0, tx.clone());
    assert_eq!(
        (starting.phase(), starting.session()),
        (Phase::Starting, None)
    );
    let loading = St::new(Key::Session("s".into()), 0.0, tx);
    assert_eq!(
        (loading.phase(), loading.session()),
        (Phase::Loading, Some("s"))
    );
}

#[test]
fn only_a_starting_host_adopts_a_session() {
    for phase in PHASES {
        let (mut st, rx) = host(phase);
        let before = st.key().clone();
        let adopted = st.adopt("new", 105.0, &json!({}));
        assert_eq!(adopted, phase == Phase::Starting, "{phase:?}");
        if adopted {
            assert_eq!(
                (st.phase(), st.key(), st.session()),
                (Phase::Idle, &Key::Session("new".into()), Some("new"))
            );
            assert_eq!(st.last_used(), 105.0);
            let all: Vec<Event> = rx.try_iter().collect();
            assert_eq!(all, [("new".to_string(), Change::Started)]);
        } else {
            assert_eq!((st.phase(), st.key()), (phase, &before));
            assert_eq!(said(&rx), []);
        }
    }
}

#[test]
fn only_a_loading_host_loads() {
    for phase in PHASES {
        let (mut st, rx) = host(phase);
        st.loaded(105.0, &json!({}));
        if phase == Phase::Loading {
            assert_eq!(st.phase(), Phase::Idle);
            assert_eq!(said(&rx), [Change::Started]);
        } else {
            assert_eq!(st.phase(), phase);
            assert_eq!(said(&rx), []);
        }
    }
}

#[test]
fn prompts_held_while_loading_are_routed_in_order_once_loaded() {
    let (mut st, rx) = host(Phase::Loading);
    for (text, outbox, delivery) in [
        ("a", "o1", Delivery::Queue),
        ("b", "o2", Delivery::Steer),
        ("c", "o3", Delivery::Queue),
    ] {
        assert_eq!(st.prompt(101.0, text, outbox, delivery), Ok(Route::Loading));
    }
    assert_eq!(said(&rx), []);
    let routed = st.loaded(104.0, &json!({}));
    let routes: Vec<(Route, &str, &str)> = routed
        .iter()
        .map(|(r, h)| (*r, h.text.as_str(), h.outbox.as_str()))
        .collect();
    assert_eq!(
        routes,
        [
            (Route::Prompt, "a", "o1"),
            (Route::Steer, "b", "o2"),
            (Route::Queue, "c", "o3")
        ]
    );
    assert_eq!(st.phase(), Phase::Working);
    assert_eq!(said(&rx), [Change::Started]);
    st.accepted("o1");
    assert_eq!(said(&rx), [Change::Working], "shown once the host took it");
    assert_eq!(st.loaded(105.0, &json!({})), []);
}

#[test]
fn only_a_loading_host_holds_a_prompt_from_birth() {
    for phase in PHASES {
        let (mut st, rx) = host(phase);
        st.hold(Held {
            text: "a".into(),
            outbox: "o1".into(),
            delivery: Delivery::Queue,
        });
        let held = phase == Phase::Loading;
        assert_eq!(st.loaded(101.0, &json!({})).len(), usize::from(held));
        let expected = match held {
            true => vec![Change::Started],
            false => Vec::new(),
        };
        assert_eq!(said(&rx), expected, "{phase:?}");
    }
    let (mut st, rx) = host(Phase::Loading);
    st.hold(Held {
        text: "a".into(),
        outbox: "o1".into(),
        delivery: Delivery::Queue,
    });
    st.gone(Some("no such session".into()));
    assert_eq!(said(&rx), [failed("no such session")]);
}

#[test]
fn a_prompt_starts_a_turn_when_idle_and_queues_or_steers_while_working() {
    let (mut st, rx) = host(Phase::Idle);
    assert_eq!(
        st.prompt(110.0, "a", "o1", Delivery::Steer),
        Ok(Route::Prompt)
    );
    assert_eq!((st.phase(), st.last_used()), (Phase::Working, 110.0));
    assert_eq!(
        st.prompt(111.0, "b", "o2", Delivery::Queue),
        Ok(Route::Queue)
    );
    assert_eq!(
        st.prompt(112.0, "c", "o3", Delivery::Steer),
        Ok(Route::Steer)
    );
    assert_eq!(said(&rx), [], "not shown before the host takes it");
    st.accepted("o1");
    st.accepted("o1");
    assert_eq!(said(&rx), [Change::Working]);
}

#[test]
fn a_prompt_the_host_never_took_ends_without_a_turn_being_shown() {
    for answer in [
        Err("A turn is running.".to_string()),
        Ok(json!({"stopReason": "end_turn", "_meta": {"duplicate": true}})),
    ] {
        let (mut st, rx) = host(Phase::Idle);
        st.prompt(110.0, "a", "o1", Delivery::Queue).unwrap();
        st.turn_ended(111.0, answer);
        assert_eq!(st.phase(), Phase::Idle);
        assert_eq!(said(&rx), []);
    }
    let (mut st, rx) = host(Phase::Idle);
    st.prompt(110.0, "a", "o1", Delivery::Queue).unwrap();
    st.turn_ended(111.0, Ok(json!({"stopReason": "end_turn"})));
    let ended = Change::TurnEnded {
        stop: Some("end_turn".into()),
        error: None,
    };
    assert_eq!(
        said(&rx),
        [Change::Working, ended],
        "a turn that ran is shown"
    );
}

#[test]
fn a_closing_or_gone_host_refuses_prompts_touches_and_options() {
    for phase in PHASES.into_iter().filter(|p| !p.open()) {
        let (mut st, rx) = host(phase);
        assert_eq!(
            st.prompt(110.0, "a", "o", Delivery::Queue),
            Err(RunError::Closing),
            "{phase:?}"
        );
        assert_eq!(st.touch(110.0), Err(RunError::Closing));
        assert_eq!(st.usable(), Err(RunError::Closing));
        assert_eq!(st.check_option("model", "a"), Err(RunError::Closing));
        assert_eq!((st.phase(), st.last_used()), (phase, 100.0));
        assert_eq!(said(&rx), []);
    }
    for phase in PHASES.into_iter().filter(|p| p.open()) {
        let (mut st, _rx) = host(phase);
        assert_eq!((st.touch(110.0), st.usable()), (Ok(()), Ok(())));
        assert_eq!(st.last_used(), 110.0);
    }
}

#[test]
fn a_turn_that_ends_goes_idle_and_drops_what_waits() {
    let (mut st, rx) = host(Phase::Working);
    st.permission_asked(permission(7, &["allow_once"]), 101.0);
    ask(&mut st, "q", 101.0);
    said(&rx);
    st.turn_ended(120.0, Ok(json!({"stopReason": "end_turn"})));
    assert_eq!((st.phase(), st.last_used()), (Phase::Idle, 120.0));
    assert!(st.permission().is_none() && st.idle());
    let ended = Change::TurnEnded {
        stop: Some("end_turn".into()),
        error: None,
    };
    assert_eq!(
        said(&rx),
        [
            gone_permission("7", "cancelled"),
            gone_ask("q", false),
            ended
        ]
    );
    st.turn_ended(130.0, Err("again".into()));
    assert_eq!((st.phase(), st.last_used()), (Phase::Idle, 120.0));
    assert_eq!(said(&rx), []);
}

#[test]
fn only_a_running_turn_ends() {
    for phase in PHASES {
        let (mut st, rx) = host(phase);
        st.turn_ended(120.0, Err("boom".into()));
        let after = match phase {
            Phase::Working => Phase::Idle,
            Phase::Closing { turn: true } => Phase::Closing { turn: false },
            other => other,
        };
        assert_eq!(st.phase(), after, "{phase:?}");
        let expected = if phase.turn() {
            vec![failed("boom")]
        } else {
            Vec::new()
        };
        assert_eq!(said(&rx), expected, "{phase:?}");
    }
}

#[test]
fn closing_answers_what_waits_fails_held_prompts_and_keeps_the_turn() {
    let (mut st, rx) = host(Phase::Working);
    st.permission_asked(permission(7, &["allow_once"]), 101.0);
    ask(&mut st, "q", 101.0);
    said(&rx);
    let replies = st.close().unwrap();
    let unanswered = json!({"notchling": {"unanswered": true}});
    let mut dismissed = cancelled();
    dismissed["_meta"] = unanswered.clone();
    assert_eq!(
        replies,
        [
            (json!(7), dismissed),
            (json!("q"), json!({"_meta": unanswered}))
        ]
    );
    assert_eq!(st.phase(), Phase::Closing { turn: true });
    assert!(st.permission().is_none());
    assert_eq!(
        said(&rx),
        [gone_permission("7", "cancelled"), gone_ask("q", false)]
    );
    assert!(st.close().is_none());

    let (mut st, rx) = host(Phase::Loading);
    st.prompt(101.0, "a", "o1", Delivery::Queue).unwrap();
    st.prompt(101.0, "b", "o2", Delivery::Queue).unwrap();
    assert_eq!(st.close(), Some(Vec::new()));
    assert_eq!(st.phase(), Phase::Closing { turn: false });
    let closing = failed("the session is closing");
    assert_eq!(said(&rx), [closing.clone(), closing]);
    assert_eq!(st.loaded(102.0, &json!({})), []);
    assert_eq!(said(&rx), []);
}

#[test]
fn gone_is_final_and_closed_is_said_only_once_it_has_left() {
    let (mut st, rx) = host(Phase::Working);
    st.permission_asked(permission(7, &["allow_once"]), 101.0);
    ask(&mut st, "q", 101.0);
    said(&rx);
    st.left();
    assert!(st.gone(Some("boom".into())));
    assert_eq!(st.phase(), Phase::Gone);
    assert!(!st.gone(None));
    st.chunk(130.0);
    st.turn_ended(130.0, Err("late".into()));
    st.say(Change::Started);
    assert_eq!(
        said(&rx),
        [
            gone_permission("7", "cancelled"),
            gone_ask("q", false),
            failed("boom")
        ]
    );
    st.left();
    assert_eq!(said(&rx), [Change::Closed]);
}

#[test]
fn gone_fails_held_prompts_and_names_the_default_reason() {
    let (mut st, rx) = host(Phase::Loading);
    st.prompt(101.0, "a", "o1", Delivery::Queue).unwrap();
    st.gone(None);
    assert_eq!(said(&rx), [failed("Notchling Agent stopped.")]);
    let (mut st, rx) = host(Phase::Closing { turn: true });
    st.gone(None);
    assert_eq!(said(&rx), [failed("Notchling Agent stopped.")]);
    for phase in [Phase::Idle, Phase::Closing { turn: false }] {
        let (mut st, rx) = host(phase);
        st.gone(Some("why".into()));
        assert_eq!(said(&rx), []);
    }
}

#[test]
fn a_host_with_no_session_says_nothing_even_when_it_goes() {
    let (mut st, rx) = host(Phase::Starting);
    st.chunk(101.0);
    assert!(st.close().is_some());
    assert!(st.gone(None));
    st.left();
    assert_eq!(said(&rx), []);
}

#[test]
fn nothing_changes_or_is_said_once_gone() {
    let (mut st, rx) = host(Phase::Gone);
    assert!(!st.adopt("x", 1.0, &json!({})));
    assert_eq!(st.loaded(1.0, &json!({})), []);
    assert!(st.prompt(1.0, "a", "o", Delivery::Queue).is_err());
    assert_eq!(st.permission_asked(permission(1, &[]), 1.0), []);
    assert_eq!(ask(&mut st, "q", 1.0), []);
    assert!(st.answer_permission("1", None).is_err());
    assert!(st.answer_ask("q", None).is_err());
    assert_eq!(st.cancel(), (Vec::new(), false));
    st.chunk(1.0);
    st.config_changed(ConfigOption::parse(Some(
        &json!([{"id": "m", "type": "select"}]),
    )));
    st.option_set("m", "a", Vec::new());
    st.turn_ended(1.0, Ok(json!({})));
    let reaped = st.expire(10_000.0, &timing());
    assert!(reaped.replies.is_empty() && !reaped.close);
    assert!(st.close().is_none() && !st.close_idle() && !st.gone(None));
    assert!(!st.overdue(10_000.0, 1.0));
    assert_eq!((st.phase(), st.last_used()), (Phase::Gone, 100.0));
    assert!(st.permission().is_none() && st.config().is_empty());
    assert_eq!(said(&rx), []);
}

#[test]
fn a_permission_or_question_is_shown_only_while_ready() {
    for phase in PHASES {
        let (mut st, rx) = host(phase);
        let replies = st.permission_asked(permission(7, &["allow_once"]), 101.0);
        let asked = ask(&mut st, "q", 101.0);
        match phase {
            Phase::Idle | Phase::Working => {
                assert!(replies.is_empty() && asked.is_empty());
                assert!(st.permission().unwrap().rpc_text().starts_with("7~"));
                let said = said(&rx);
                assert!(
                    matches!(&said[0], Change::Permission(p) if p.rpc_text().starts_with("7~"))
                );
                assert!(matches!(&said[1], Change::Ask { rpc_id, .. } if rpc_id == "q"));
                assert_eq!(said.len(), 2);
            }
            Phase::Starting | Phase::Loading => {
                let unanswered = json!({"notchling": {"unanswered": true}});
                let mut dismissed = cancelled();
                dismissed["_meta"] = unanswered.clone();
                assert_eq!(replies, [(json!(7), dismissed)]);
                assert_eq!(asked, [(json!("q"), json!({"_meta": unanswered}))]);
                assert!(st.permission().is_none());
                assert!(st.answer_ask("q", None).is_err());
                assert_eq!(said(&rx), []);
            }
            Phase::Closing { .. } | Phase::Gone => {
                assert!(replies.is_empty() && asked.is_empty(), "{phase:?}");
                assert!(st.permission().is_none());
                assert!(st.answer_ask("q", None).is_err());
                assert_eq!(said(&rx), []);
            }
        }
    }
}

#[test]
fn a_new_permission_or_question_cancels_the_old_one_first() {
    let (mut st, rx) = host(Phase::Working);
    st.permission_asked(permission(7, &["allow_once"]), 101.0);
    ask(&mut st, "q1", 101.0);
    said(&rx);
    let unanswered = json!({"notchling": {"unanswered": true}});
    let mut dismissed = cancelled();
    dismissed["_meta"] = unanswered.clone();
    assert_eq!(
        st.permission_asked(permission(8, &["allow_once"]), 102.0),
        [(json!(7), dismissed)]
    );
    assert_eq!(
        ask(&mut st, "q2", 102.0),
        [(json!("q1"), json!({"_meta": unanswered}))]
    );
    let said = said(&rx);
    assert_eq!(said[0], gone_permission("7", "cancelled"));
    assert!(matches!(&said[1], Change::Permission(p) if p.rpc_text().starts_with("8~")));
    assert_eq!(said[2], gone_ask("q1", false));
    assert!(matches!(&said[3], Change::Ask { rpc_id, .. } if rpc_id == "q2"));
    assert!(st.permission().unwrap().rpc_text().starts_with("8~"));
}

#[test]
fn the_first_answer_wins_and_a_wrong_one_keeps_it_waiting() {
    let (mut st, rx) = host(Phase::Working);
    st.permission_asked(permission(7, &["allow_once", "reject_once"]), 101.0);
    ask(&mut st, "q", 101.0);
    said(&rx);
    let (rpc, question) = (permission_id(&st), ask_id(&st));
    assert!(st.answer_permission("8", Some("allow_once")).is_err());
    assert!(st.answer_permission(&rpc, Some("maybe")).is_err());
    assert!(st.answer_ask("other", Some("a")).is_err());
    assert!(st.permission().is_some());
    assert_eq!(said(&rx), []);
    let selected = json!({"outcome": {"outcome": "selected", "optionId": "allow_once"}});
    assert_eq!(
        st.answer_permission(&rpc, Some("allow_once")),
        Ok(("allow_once".to_string(), (json!(7), selected)))
    );
    assert!(st.answer_permission(&rpc, Some("reject_once")).is_err());
    assert_eq!(
        st.answer_ask(&question, Some("a")),
        Ok((json!("q"), json!({"answer": "a"})))
    );
    assert!(st.answer_ask(&question, Some("b")).is_err());
    assert_eq!(
        said(&rx),
        [gone_permission("7", "allow_once"), gone_ask("q", true)]
    );
    st.permission_asked(permission(9, &["allow_once"]), 101.0);
    ask(&mut st, "q9", 101.0);
    said(&rx);
    assert_eq!(
        st.answer_permission(&permission_id(&st), None),
        Ok(("cancelled".to_string(), (json!(9), cancelled())))
    );
    assert_eq!(
        st.answer_ask(&ask_id(&st), None),
        Ok((json!("q9"), json!({})))
    );
    assert_eq!(
        said(&rx),
        [gone_permission("9", "cancelled"), gone_ask("q9", false)]
    );
}

#[test]
fn cancel_answers_what_waits_and_tells_the_host_only_mid_turn() {
    for phase in PHASES {
        let (mut st, rx) = host(phase);
        st.permission_asked(permission(7, &["allow_once"]), 101.0);
        said(&rx);
        let (replies, notify) = st.cancel();
        assert_eq!(notify, phase == Phase::Working, "{phase:?}");
        let ready = matches!(phase, Phase::Idle | Phase::Working);
        assert_eq!(replies.len(), usize::from(ready), "{phase:?}");
        assert!(replies.iter().all(|(_, r)| r.get("_meta").is_none()));
        assert_eq!(said(&rx).len(), usize::from(ready));
        assert_eq!(st.phase(), phase);
    }
}

#[test]
fn a_stale_permission_is_rejected_and_a_stale_question_left_unanswered() {
    let (mut st, rx) = host(Phase::Working);
    st.permission_asked(permission(7, &["allow_once", "reject_once"]), 100.0);
    ask(&mut st, "q", 100.0);
    said(&rx);
    let early = st.expire(700.0, &timing());
    assert!(early.replies.is_empty() && !early.close);
    assert_eq!(said(&rx), []);
    let late = st.expire(700.5, &timing());
    let rejected = json!({"outcome": {"outcome": "selected", "optionId": "reject_once"}, "_meta": {"notchling": {"unanswered": true}}});
    let unanswered = json!({"_meta": {"notchling": {"unanswered": true}}});
    assert_eq!(
        late.replies,
        [(json!(7), rejected), (json!("q"), unanswered)]
    );
    assert!(!late.close);
    assert_eq!(
        said(&rx),
        [gone_permission("7", "timeout"), gone_ask("q", false)]
    );
    st.permission_asked(permission(8, &["allow_once"]), 100.0);
    assert_eq!(
        st.expire(701.0, &timing()).replies,
        [(
            json!(8),
            json!({"outcome": {"outcome": "cancelled"}, "_meta": {"notchling": {"unanswered": true}}})
        )]
    );
}

#[test]
fn only_a_host_idle_for_too_long_is_closed_by_expire() {
    for phase in PHASES {
        let (mut st, rx) = host(phase);
        assert!(!st.expire(700.0, &timing()).close, "{phase:?}");
        let closed = st.expire(700.5, &timing()).close;
        assert_eq!(closed, phase == Phase::Idle, "{phase:?}");
        let after = if closed {
            Phase::Closing { turn: false }
        } else {
            phase
        };
        assert_eq!(st.phase(), after);
        assert_eq!(said(&rx), []);
    }
    let (mut st, _rx) = host(Phase::Idle);
    st.permission_asked(permission(7, &["allow_once"]), 100.0);
    let reaped = st.expire(700.5, &timing());
    assert_eq!((reaped.replies.len(), reaped.close), (1, false));
    assert!(st.expire(700.5, &timing()).close);
}

#[test]
fn only_an_idle_host_with_nothing_waiting_can_be_evicted() {
    for phase in PHASES {
        let (mut st, _rx) = host(phase);
        assert_eq!(st.idle(), phase == Phase::Idle, "{phase:?}");
        assert_eq!(st.close_idle(), phase == Phase::Idle, "{phase:?}");
    }
    let (mut st, _rx) = host(Phase::Idle);
    st.permission_asked(permission(7, &["allow_once"]), 100.0);
    assert!(!st.idle() && !st.close_idle());
    let rpc = permission_id(&st);
    st.answer_permission(&rpc, None).unwrap();
    ask(&mut st, "q", 100.0);
    assert!(!st.idle() && !st.close_idle());
    assert_eq!(st.phase(), Phase::Idle);
}

#[test]
fn a_working_host_is_overdue_only_while_the_host_owes_an_answer() {
    let (mut st, _rx) = host(Phase::Idle);
    st.prompt(100.0, "a", "o1", Delivery::Queue).unwrap();
    assert!(!st.overdue(160.0, 60.0));
    assert!(st.overdue(160.5, 60.0), "the prompt was never taken");
    st.accepted("o1");
    assert!(!st.overdue(1_000.0, 60.0), "a turn it took may run long");
    st.prompt(200.0, "b", "o2", Delivery::Queue).unwrap();
    st.prompt(230.0, "b", "o2", Delivery::Queue).unwrap();
    assert!(!st.overdue(260.0, 60.0));
    assert!(
        st.overdue(260.5, 60.0),
        "the message was never acknowledged"
    );
    st.posted(261.0, "o2");
    assert!(!st.overdue(290.0, 60.0), "the second try has its own time");
    assert!(st.overdue(290.5, 60.0));
    st.posted(291.0, "o2");
    assert!(!st.overdue(1_000.0, 60.0));
}

#[test]
fn a_host_that_loaded_and_owes_no_answer_is_never_overdue() {
    for phase in PHASES {
        let (st, _rx) = host(phase);
        let unloaded = matches!(phase, Phase::Starting | Phase::Loading);
        assert!(!st.overdue(160.0, 60.0), "{phase:?}");
        assert_eq!(st.overdue(160.5, 60.0), unloaded, "{phase:?}");
    }
}

#[test]
fn chunks_and_config_updates_count_only_between_started_and_the_end_of_the_turn() {
    let fresh = || ConfigOption::parse(Some(&json!([{"id": "m", "type": "select"}])));
    for phase in PHASES {
        let (mut st, rx) = host(phase);
        st.chunk(150.0);
        st.config_changed(Vec::new());
        st.config_changed(fresh());
        let streams = matches!(
            phase,
            Phase::Idle | Phase::Working | Phase::Closing { turn: true }
        );
        let expected = if streams {
            vec![Change::Chunk, Change::Config]
        } else {
            Vec::new()
        };
        assert_eq!(said(&rx), expected, "{phase:?}");
        assert_eq!(st.last_used(), if streams { 150.0 } else { 100.0 });
        assert_eq!(st.config().len(), usize::from(phase != Phase::Gone));
    }
}

#[test]
fn an_option_is_checked_against_the_known_values_then_set() {
    let (mut st, rx) = host(Phase::Idle);
    assert!(st.check_option("model", "a").is_err());
    let options = json!([{"id": "model", "name": "Model", "type": "select", "currentValue": "a",
        "options": [{"value": "a", "name": "A"}, {"value": "b", "name": "B"}]}]);
    st.config_changed(ConfigOption::parse(Some(&options)));
    assert_eq!(st.check_option("model", "b"), Ok(()));
    assert!(st.check_option("model", "z").is_err());
    assert!(st.check_option("other", "a").is_err());
    st.option_set("model", "b", Vec::new());
    assert_eq!(st.config()[0].current, "b");
    st.option_set("model", "b", ConfigOption::parse(Some(&options)));
    assert_eq!(st.config()[0].current, "a");
    assert_eq!(said(&rx), [Change::Config, Change::Config, Change::Config]);
}

#[test]
fn a_prompt_taken_back_while_loading_is_never_routed() {
    let (mut st, _rx) = host(Phase::Loading);
    for (text, outbox) in [("a", "o1"), ("b", "o2")] {
        let held = st.prompt(101.0, text, outbox, Delivery::Queue);
        assert_eq!(held, Ok(Route::Loading));
    }
    assert!(st.unhold("o1"));
    assert!(!st.unhold("o1"));
    let routed = st.loaded(104.0, &json!({}));
    let outboxes: Vec<&str> = routed.iter().map(|(_, h)| h.outbox.as_str()).collect();
    assert_eq!(outboxes, ["o2"]);
    assert!(!st.unhold("o2"), "a routed prompt is on the pipe, not held");
}
