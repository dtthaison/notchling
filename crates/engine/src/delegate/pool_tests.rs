use super::*;

const NOW: f64 = 1_794_400_000.0;

fn account(id: &str, session: Option<f64>, week: Option<f64>) -> PoolAccount {
    PoolAccount {
        id: id.into(),
        label: format!("{id}@example.invalid"),
        active: false,
        reachable: true,
        signed_out: false,
        session,
        week,
        hits: Vec::new(),
        ..PoolAccount::default()
    }
}

fn hit(until: f64) -> ModelQuota {
    ModelQuota {
        model: None,
        out: Out {
            pool: Tool::Claude.title().into(),
            what: "limit reached".into(),
            resets_at: Some(until),
        },
        expires_at: until,
        recorded_at: None,
    }
}

fn seat(accounts: &[PoolAccount], base: Verdict) -> (Verdict, Option<String>) {
    let (verdict, seat) = settle(Tool::Claude, "opus", accounts, base, NOW);
    (verdict, seat.map(|s| s.id))
}

#[test]
fn the_account_with_the_most_room_is_picked() {
    let accounts = [
        account("a", Some(40.0), Some(70.0)),
        account("b", Some(10.0), Some(20.0)),
        account("c", Some(60.0), Some(10.0)),
    ];
    assert_eq!(
        seat(&accounts, Verdict::Room),
        (Verdict::Room, Some("b".into()))
    );
}

#[test]
fn an_account_with_unknown_limits_ranks_after_known_ones() {
    let accounts = [
        account("a", None, None),
        account("b", Some(80.0), Some(80.0)),
    ];
    assert_eq!(seat(&accounts, Verdict::Room).1, Some("b".into()));
}

#[test]
fn ties_keep_the_active_account_then_the_listed_order() {
    let mut active = account("b", Some(10.0), None);
    active.active = true;
    let accounts = [
        account("a", Some(10.0), None),
        active,
        account("c", Some(10.0), None),
    ];
    let ranked = rank(Tool::Claude, "opus", &accounts, None, true, NOW);
    assert_eq!(ranked.best.map(|s| s.id), Some("b".into()));
    let plain = [
        account("a", Some(10.0), None),
        account("c", Some(10.0), None),
    ];
    assert_eq!(seat(&plain, Verdict::Room).1, Some("a".into()));
}

#[test]
fn accounts_past_the_full_mark_signed_out_or_not_turned_on_are_dropped() {
    let mut signed_out = account("b", Some(0.0), None);
    signed_out.signed_out = true;
    let mut off = account("c", Some(0.0), None);
    off.reachable = false;
    let accounts = [
        account("a", Some(FULL_AT), None),
        signed_out,
        off,
        account("d", Some(84.0), Some(10.0)),
    ];
    assert_eq!(seat(&accounts, Verdict::Room).1, Some("d".into()));
}

#[test]
fn stored_limit_hits_drop_the_accounts_and_say_when_the_first_is_back() {
    let mut hit_a = account("a", Some(0.0), Some(0.0));
    hit_a.hits = vec![hit(NOW + 600.0)];
    let mut hit_b = account("b", Some(0.0), Some(0.0));
    hit_b.hits = vec![hit(NOW + 300.0)];
    let (verdict, picked) = seat(&[hit_a, hit_b], Verdict::Room);
    assert_eq!(picked, None);
    assert_eq!(
        verdict,
        Verdict::Out(Out {
            pool: "Claude Code".into(),
            what: "no account has room".into(),
            resets_at: Some(NOW + 300.0),
        })
    );
}

#[test]
fn an_expired_hit_does_not_count() {
    let mut a = account("a", Some(0.0), None);
    a.hits = vec![hit(NOW - 1.0)];
    assert_eq!(seat(&[a], Verdict::Room).1, Some("a".into()));
}

#[test]
fn when_the_active_login_is_known_to_be_out_another_account_takes_over() {
    let mut active = account("a", Some(5.0), None);
    active.active = true;
    let accounts = [active, account("b", Some(50.0), None)];
    let out = Verdict::Out(Out {
        pool: "Codex".into(),
        what: "5-hour quota used up".into(),
        resets_at: None,
    });
    assert_eq!(
        seat(&accounts, out.clone()),
        (Verdict::Room, Some("b".into()))
    );
    assert_eq!(seat(&accounts[..1], out.clone()), (out, None));
}

#[test]
fn nothing_having_room_keeps_a_signed_out_verdict() {
    let mut a = account("a", Some(0.0), None);
    a.signed_out = true;
    assert_eq!(seat(&[a], Verdict::SignedOut), (Verdict::SignedOut, None));
}

fn busy(id: &str, used: f64, jobs: u32) -> PoolAccount {
    let mut a = account(id, Some(used), None);
    a.jobs = jobs;
    a.gemini_jobs = jobs;
    a
}

fn agy(accounts: &[PoolAccount]) -> (Verdict, Option<Seat>) {
    settle(Tool::Agy, "gemini-4-carbon", accounts, Verdict::Room, NOW)
}

#[test]
fn an_antigravity_account_with_two_gemini_jobs_is_skipped_with_a_reason() {
    let (verdict, seat) = agy(&[busy("a", 5.0, 2), busy("b", 40.0, 0)]);
    let seat = seat.unwrap();
    assert_eq!(verdict, Verdict::Room);
    assert_eq!(seat.id, "b");
    assert_eq!(seat.skipped.len(), 1);
    assert!(seat.skipped[0].starts_with("a@example.invalid: 2 Gemini jobs"));
}

#[test]
fn one_gemini_job_still_leaves_room_on_an_account() {
    let (_, seat) = agy(&[busy("a", 5.0, 1)]);
    assert_eq!(seat.unwrap().id, "a");
}

#[test]
fn the_gemini_cap_does_not_hold_other_tools_or_models() {
    let accounts = [busy("a", 5.0, 3)];
    let claude = settle(Tool::Claude, "opus", &accounts, Verdict::Room, NOW);
    assert_eq!(claude.1.unwrap().id, "a");
    let other = settle(Tool::Agy, "claude-sonnet", &accounts, Verdict::Room, NOW);
    assert_eq!(other.1.unwrap().id, "a");
}

#[test]
fn past_seventy_percent_one_job_is_the_most_and_past_eighty_five_none() {
    let (_, seat) = settle(
        Tool::Claude,
        "opus",
        &[busy("a", 72.0, 1), busy("b", 80.0, 0)],
        Verdict::Room,
        NOW,
    );
    let seat = seat.unwrap();
    assert_eq!(seat.id, "b");
    assert!(seat.skipped[0].contains("72% used with 1 running"));
    let (verdict, none) = settle(
        Tool::Claude,
        "opus",
        &[busy("a", 72.0, 1)],
        Verdict::Room,
        NOW,
    );
    assert!(none.is_none());
    assert!(
        matches!(verdict, Verdict::Out(out) if out.what == "every account with room is at its job limit")
    );
}

#[test]
fn live_jobs_spread_work_to_the_next_account() {
    let accounts = [busy("a", 10.0, 1), busy("b", 15.0, 0)];
    assert_eq!(seat(&accounts, Verdict::Room).1, Some("b".into()));
}

#[test]
fn a_sooner_reset_wins_when_the_room_is_alike() {
    let mut a = account("a", Some(21.0), None);
    a.resets_at = Some(NOW + 7200.0);
    let mut b = account("b", Some(28.0), None);
    b.resets_at = Some(NOW + 600.0);
    assert_eq!(seat(&[a, b], Verdict::Room).1, Some("b".into()));
}

#[test]
fn the_caller_is_left_out_unless_it_is_the_only_one() {
    let accounts = [
        account("a", Some(1.0), None),
        account("b", Some(50.0), None),
    ];
    let one = rank(Tool::Claude, "", &accounts, Some("a"), true, NOW);
    assert_eq!(one.best.unwrap().id, "b");
    let only = rank(Tool::Claude, "", &accounts[..1], Some("a"), true, NOW);
    assert_eq!(only.best.unwrap().id, "a");
}

#[test]
fn an_account_turned_off_is_never_picked_and_says_why() {
    let accounts = [
        PoolAccount {
            off: true,
            ..account("a", Some(5.0), Some(5.0))
        },
        account("b", Some(60.0), Some(10.0)),
    ];
    let ranking = rank(Tool::Codex, "gpt-6.2-sol", &accounts, None, true, NOW);
    let best = ranking.best.unwrap();
    assert_eq!(best.id, "b");
    assert_eq!(
        best.skipped,
        vec!["a@example.invalid: turned off for delegated work"]
    );
    assert!(!ranking.only_off);
}

#[test]
fn when_every_account_is_off_the_pool_has_no_room_for_that_reason() {
    let accounts = [PoolAccount {
        off: true,
        ..account("a", Some(5.0), None)
    }];
    let (verdict, seat) = settle(Tool::Codex, "gpt-6.2-sol", &accounts, Verdict::Room, NOW);
    assert!(seat.is_none());
    let Verdict::Out(out) = verdict else {
        panic!("not out");
    };
    assert_eq!(out.what, "every account is turned off for delegated work");
}

fn agy_account(id: &str, gemini: f64, third_party: f64) -> PoolAccount {
    PoolAccount {
        pools: vec![
            PoolUse {
                session_resets_at: None,
                name: "Gemini Models".into(),
                session: Some(gemini),
                week: None,
                week_resets_at: None,
            },
            PoolUse {
                session_resets_at: None,
                name: "Claude and GPT models".into(),
                session: None,
                week: Some(third_party),
                week_resets_at: None,
            },
        ],
        ..account(id, Some(gemini.max(third_party)), None)
    }
}

#[test]
fn an_antigravity_account_is_full_only_in_the_pool_its_model_uses() {
    let accounts = [agy_account("a", 95.0, 10.0), agy_account("b", 50.0, 96.0)];
    let gemini = rank(Tool::Agy, "gemini-4-hydrogen", &accounts, None, true, NOW);
    assert_eq!(gemini.best.map(|s| s.id), Some("b".into()));
    let claude = rank(Tool::Agy, "claude-sonnet-5-5", &accounts, None, true, NOW);
    assert_eq!(claude.best.map(|s| s.id), Some("a".into()));
}

#[test]
fn an_antigravity_pool_full_on_every_account_has_no_seat() {
    let accounts = [agy_account("a", 95.0, 10.0), agy_account("b", 88.0, 0.0)];
    let gemini = rank(Tool::Agy, "gemini-4-hydrogen", &accounts, None, true, NOW);
    assert!(gemini.best.is_none());
}

#[test]
fn an_account_without_its_pool_falls_back_to_its_overall_use() {
    let a = account("a", Some(90.0), None);
    assert_eq!(a.used_for(Tool::Agy, "gemini-4-hydrogen"), Some(90.0));
    let b = agy_account("b", 30.0, 70.0);
    assert_eq!(b.used_for(Tool::Codex, "gpt-6.2-sol"), Some(70.0));
    assert_eq!(b.used_for(Tool::Agy, "gemini-4-argon"), Some(70.0));
}

fn individual(model: &str, until: f64) -> ModelQuota {
    ModelQuota {
        model: Some(model.into()),
        out: Out {
            pool: "Gemini Models".into(),
            what: "individual quota used up".into(),
            resets_at: Some(until),
        },
        expires_at: until,
        recorded_at: Some(NOW - 60.0),
    }
}

fn out_on_carbon(id: &str, until: f64) -> PoolAccount {
    PoolAccount {
        hits: vec![individual("gemini-4-carbon", until)],
        ..agy_account(id, 4.0, 0.0)
    }
}

#[test]
fn every_antigravity_account_out_of_its_individual_quota_leaves_no_seat_in_that_pool() {
    let accounts = [
        PoolAccount {
            active: true,
            ..out_on_carbon("a", NOW + 7_200.0)
        },
        out_on_carbon("b", NOW + 3_600.0),
        out_on_carbon("c", NOW + 9_000.0),
    ];
    for model in ["gemini-4-carbon", "gemini-3.8-flash", ""] {
        let ranked = rank(Tool::Agy, model, &accounts, None, true, NOW);
        assert!(ranked.best.is_none(), "{model} got a seat");
        assert_eq!(ranked.next_reset, Some(NOW + 3_600.0), "{model}");
    }
    let (verdict, seat) = settle(Tool::Agy, "gemini-3.8-flash", &accounts, Verdict::Room, NOW);
    assert!(seat.is_none());
    assert!(matches!(verdict, Verdict::Out(_)));
    let out = all_out(Tool::Agy, "gemini-3.8-flash", &accounts, NOW).unwrap();
    assert_eq!(out.pool, "Gemini Models");
    assert_eq!(out.resets_at, Some(NOW + 3_600.0));
    let claude = rank(Tool::Agy, "claude-sonnet-5-5", &accounts, None, true, NOW);
    assert!(claude.best.is_some());
}

#[test]
fn one_antigravity_account_still_in_the_pool_keeps_it_open() {
    let accounts = [
        out_on_carbon("a", NOW + 3_600.0),
        agy_account("b", 4.0, 0.0),
    ];
    assert!(all_out(Tool::Agy, "gemini-3.8-flash", &accounts, NOW).is_none());
    let ranked = rank(Tool::Agy, "gemini-3.8-flash", &accounts, None, true, NOW);
    assert!(ranked.best.is_some());
    let expired = [out_on_carbon("a", NOW - 1.0), out_on_carbon("b", NOW - 1.0)];
    assert!(all_out(Tool::Agy, "gemini-3.8-flash", &expired, NOW).is_none());
    let signed_out = [
        out_on_carbon("a", NOW + 3_600.0),
        PoolAccount {
            signed_out: true,
            ..agy_account("b", 4.0, 0.0)
        },
    ];
    assert!(all_out(Tool::Agy, "gemini-3.8-flash", &signed_out, NOW).is_some());
    assert!(all_out(Tool::Codex, "gpt-6.2-sol", &accounts[..1], NOW).is_none());
}

#[test]
fn the_reading_of_an_antigravity_pool_every_account_is_out_of_is_not_usable() {
    use crate::delegate::quota::{readiness, Pool as Reading, Quota, Window};
    let accounts = [
        out_on_carbon("a", NOW + 7_200.0),
        out_on_carbon("b", NOW + 3_600.0),
    ];
    let window = |percent: f64| Window {
        label: "5h".into(),
        percent,
        resets_at: Some(NOW + 18_000.0),
        projected: false,
    };
    let mut reading = Some(Quota {
        fetched: NOW - 120.0,
        signed_in: true,
        reached: None,
        pools: vec![
            Reading {
                name: "Gemini Models".into(),
                windows: vec![window(4.0)],
            },
            Reading {
                name: "Claude and GPT models".into(),
                windows: vec![window(0.0)],
            },
        ],
    });
    assert!(readiness(reading.as_ref(), Tool::Agy, NOW).pools[0].usable);
    mark_all_out(&mut reading, Tool::Agy, &accounts, NOW);
    let ready = readiness(reading.as_ref(), Tool::Agy, NOW);
    assert!(!ready.pools[0].usable);
    assert_eq!(ready.pools[0].reason, Some("pool_full"));
    let marked = ready.pools[0].windows.last().unwrap();
    assert_eq!(marked.label, ALL_OUT_LABEL);
    assert_eq!(marked.resets_at, Some(NOW + 3_600.0));
    assert!(ready.pools[1].usable);
    let mut none = None;
    mark_all_out(&mut none, Tool::Agy, &accounts, NOW);
    let pools = readiness(none.as_ref(), Tool::Agy, NOW).pools;
    assert_eq!(pools.len(), 1);
    assert_eq!(pools[0].name, "Gemini Models");
    assert!(!pools[0].usable);
    let mut open = None;
    mark_all_out(&mut open, Tool::Agy, &accounts[..1], NOW + 7_300.0);
    assert!(open.is_none());
}

#[test]
fn an_account_whose_pool_has_no_reading_falls_back_to_its_overall_use() {
    let a = PoolAccount {
        pools: vec![PoolUse {
            session_resets_at: None,
            name: "Gemini Models".into(),
            session: None,
            week: None,
            week_resets_at: None,
        }],
        ..account("a", Some(92.0), None)
    };
    assert_eq!(a.used_for(Tool::Agy, "gemini-4-hydrogen"), Some(92.0));
    let ranked = rank(Tool::Agy, "gemini-4-hydrogen", &[a], None, true, NOW);
    assert!(ranked.best.is_none());
}

fn picked_from(accounts: &[PoolAccount], caller: Option<&str>) -> Option<String> {
    rank(Tool::Claude, "", accounts, caller, true, NOW)
        .best
        .map(|seat| seat.id)
}

#[test]
fn a_failed_login_gets_no_job_even_when_every_other_account_is_full() {
    let dead = PoolAccount {
        login_failed: true,
        ..account("dead", Some(0.0), Some(0.0))
    };
    let live = account("live", Some(80.0), None);
    let both = [dead.clone(), live];
    assert_eq!(picked_from(&both, None).as_deref(), Some("live"));
    assert_eq!(picked_from(&both, Some("live")).as_deref(), Some("live"));
    let unknown = [dead.clone(), account("unknown", None, None)];
    assert_eq!(picked_from(&unknown, None).as_deref(), Some("unknown"));
    let full = [dead.clone(), account("full", Some(100.0), None)];
    assert_eq!(picked_from(&full, None), None);
    assert_eq!(picked_from(std::slice::from_ref(&dead), None), None);
    let capped = [dead, busy("busy", 75.0, 1)];
    assert_eq!(picked_from(&capped, None), None);
    assert!(rank(Tool::Claude, "", &capped, None, true, NOW).capped);
}

#[test]
fn every_account_is_out_when_the_only_one_with_room_has_a_failed_login() {
    let dead = PoolAccount {
        login_failed: true,
        ..account("dead", Some(0.0), Some(0.0))
    };
    let full = PoolAccount {
        resets_at: Some(NOW + 60.0),
        ..account("full", Some(100.0), None)
    };
    let out = super::every_seat_out(Tool::Claude, "pool", &[dead.clone(), full], NOW);
    assert_eq!(out.and_then(|out| out.resets_at), Some(NOW + 60.0));
    assert!(super::every_seat_out(Tool::Claude, "pool", &[dead], NOW).is_none());
}

#[test]
fn a_paused_account_never_read_ranks_after_read_helpers_and_before_the_main_account() {
    let main = PoolAccount {
        active: true,
        ..account("main", Some(5.0), None)
    };
    let unread = PoolAccount {
        unread: true,
        ..account("unread", None, None)
    };
    let helper = account("helper", Some(84.0), None);
    let all = [main.clone(), unread.clone(), helper.clone()];
    assert_eq!(picked_from(&all, None).as_deref(), Some("helper"));
    let no_helper = [main.clone(), unread];
    assert_eq!(picked_from(&no_helper, None).as_deref(), Some("unread"));
    let all_read = [main, helper];
    assert_eq!(picked_from(&all_read, None).as_deref(), Some("main"));
}

#[test]
fn a_held_login_counts_as_out_for_every_tool() {
    for tool in [Tool::Codex, Tool::Agy] {
        let held = |id: &str| PoolAccount {
            held: true,
            ..account(id, Some(0.0), Some(0.0))
        };
        let reachable = |mut a: PoolAccount| {
            a.reachable = true;
            a
        };
        let all = [reachable(held("a")), reachable(held("b"))];
        assert!(super::every_seat_out(tool, "pool", &all, 100.0).is_some());
        let mixed = [
            reachable(held("a")),
            reachable(account("b", Some(0.0), Some(0.0))),
        ];
        assert!(super::every_seat_out(tool, "pool", &mixed, 100.0).is_none());
    }
}

#[test]
fn a_pool_with_only_an_unnamed_seat_has_no_room_and_names_nobody() {
    let rows = vec![PoolAccount {
        id: UNNAMED.into(),
        active: true,
        ..PoolAccount::default()
    }];
    let (verdict, seat) = settle(Tool::Codex, "gpt-6.2-sol", &rows, Verdict::Room, NOW);
    assert!(seat.is_none());
    let Verdict::Out(out) = verdict else {
        panic!("it had room");
    };
    assert_eq!(out.what, crate::words::delegate::pool_none_has_room());
}
