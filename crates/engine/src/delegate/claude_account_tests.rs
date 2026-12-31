use super::*;
use crate::settings::Settings;

fn account(id: &str, used: Option<f64>) -> Account {
    Account {
        id: id.into(),
        email: format!("{id}@example.com"),
        used,
        needs_login: false,
    }
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn own(caller: Option<&str>) -> Asker<'_> {
    Asker {
        caller,
        model: "",
        caps: Caps::OWN,
    }
}

fn all() -> Vec<Account> {
    vec![
        account("a", Some(80.0)),
        account("b", Some(20.0)),
        account("c", Some(50.0)),
    ]
}

#[test]
fn no_name_or_auto_is_auto() {
    assert_eq!(Request::parse(None), Request::Auto);
    assert_eq!(Request::parse(Some(" Auto ")), Request::Auto);
    assert_eq!(Request::parse(Some("")), Request::Auto);
    assert_eq!(Request::parse(Some("b")), Request::Named("b".into()));
}

#[test]
fn auto_takes_the_enabled_account_with_the_most_room() {
    let picked = pick(&Request::Auto, &all(), &ids(&["a", "b", "c"]), None, &[]).unwrap();
    assert_eq!(picked.id, "b");
    let picked = pick(&Request::Auto, &all(), &ids(&["a", "c"]), None, &[]).unwrap();
    assert_eq!(picked.id, "c");
}

#[test]
fn auto_skips_the_callers_account_unless_it_is_the_only_one_on() {
    let picked = pick(
        &Request::Auto,
        &all(),
        &ids(&["a", "b", "c"]),
        Some("b"),
        &[],
    )
    .unwrap();
    assert_eq!(picked.id, "c");
    let picked = pick(&Request::Auto, &all(), &ids(&["b"]), Some("b"), &[]).unwrap();
    assert_eq!(picked.id, "b");
}

#[test]
fn auto_ranks_unknown_room_last_and_ties_by_the_order() {
    let list = vec![
        account("a", None),
        account("b", Some(30.0)),
        account("c", Some(30.0)),
    ];
    let picked = pick(&Request::Auto, &list, &ids(&["a", "c", "b"]), None, &[]).unwrap();
    assert_eq!(picked.id, "c");
    let picked = pick(&Request::Auto, &list, &ids(&["a"]), None, &[]).unwrap();
    assert_eq!(picked.id, "a");
}

#[test]
fn auto_leaves_out_signed_out_accounts_and_refuses_with_none_on() {
    let mut list = all();
    list[1].needs_login = true;
    let picked = pick(&Request::Auto, &list, &ids(&["a", "b", "c"]), None, &[]).unwrap();
    assert_eq!(picked.id, "c");
    assert_eq!(
        pick(&Request::Auto, &list, &ids(&[]), None, &[]),
        Err(Refusal::NoneOnMore)
    );
    assert_eq!(
        pick(&Request::Auto, &list, &ids(&["b"]), None, &[]),
        Err(Refusal::NoneOnMore)
    );
    let alone = vec![account("a", Some(1.0))];
    assert_eq!(
        pick(&Request::Auto, &alone, &ids(&[]), None, &[]),
        Err(Refusal::NoneOnMore)
    );
    let signed_out = vec![Account {
        needs_login: true,
        ..account("a", None)
    }];
    assert_eq!(
        pick(&Request::Auto, &signed_out, &ids(&["a"]), None, &[]),
        Err(Refusal::NoneOn)
    );
}

fn gone(list: &[(&str, Option<f64>)]) -> Vec<(String, Option<f64>)> {
    list.iter().map(|(id, at)| (id.to_string(), *at)).collect()
}

#[test]
fn auto_skips_an_account_that_is_out() {
    let out = gone(&[("b", Some(1_800_000_000.0))]);
    let picked = pick(&Request::Auto, &all(), &ids(&["a", "b", "c"]), None, &out).unwrap();
    assert_eq!(picked.id, "c");
}

#[test]
fn all_out_names_the_earliest_reset() {
    let out = gone(&[
        ("a", Some(1_800_200_000.0)),
        ("b", Some(1_800_100_000.0)),
        ("c", None),
    ]);
    let refusal = pick(&Request::Auto, &all(), &ids(&["a", "b", "c"]), None, &out).unwrap_err();
    assert_eq!(
        refusal,
        Refusal::AllOut {
            earliest: Some(1_800_100_000.0),
            more: false
        }
    );
    assert_eq!(refusal.code(), "limit_reached");
    let unknown = gone(&[("a", None)]);
    let refusal = pick(&Request::Auto, &all(), &ids(&["a"]), None, &unknown).unwrap_err();
    assert_eq!(
        refusal,
        Refusal::AllOut {
            earliest: None,
            more: true
        }
    );
}

#[test]
fn all_out_says_so_and_names_the_accounts_that_are_off() {
    let out = gone(&[("a", None)]);
    let more = pick(&Request::Auto, &all(), &ids(&["a"]), None, &out).unwrap_err();
    assert!(more
        .message()
        .starts_with("Every Claude account on for delegated work is at its limit"));
    assert!(more
        .message()
        .contains("Turn on Use for delegated work for more accounts"));
    let list = vec![account("a", None)];
    let none = pick(&Request::Auto, &list, &ids(&["a"]), None, &out).unwrap_err();
    assert!(!none.message().contains("Turn on"));
    let off_but_out = gone(&[("a", None), ("b", None), ("c", None)]);
    let none = pick(&Request::Auto, &all(), &ids(&["a"]), None, &off_but_out).unwrap_err();
    assert!(!none.message().contains("Turn on"));
}

#[test]
fn a_named_account_that_is_out_is_still_allowed() {
    let out = gone(&[("b", None)]);
    let picked = pick(
        &Request::Named("b".into()),
        &all(),
        &ids(&["b"]),
        None,
        &out,
    )
    .unwrap();
    assert_eq!(picked.id, "b");
}

#[test]
fn a_named_account_is_found_by_id_or_email_and_must_be_on() {
    let on = ids(&["a", "b"]);
    let by_id = pick(&Request::Named("b".into()), &all(), &on, Some("b"), &[]).unwrap();
    assert_eq!(by_id.id, "b");
    let by_email = pick(
        &Request::Named("B@Example.com".into()),
        &all(),
        &on,
        None,
        &[],
    )
    .unwrap();
    assert_eq!(by_email.id, "b");
    let off = pick(&Request::Named("c".into()), &all(), &on, None, &[]).unwrap_err();
    assert_eq!(off, Refusal::Off(account("c", Some(50.0))));
    assert_eq!(off.code(), "switch_off");
    assert_eq!(
        off.message(),
        "c@example.com is not on for delegated work in Settings → Delegation."
    );
    let unknown = pick(&Request::Named("zed".into()), &all(), &on, None, &[]).unwrap_err();
    assert_eq!(unknown.code(), "unknown_account");
    let mut list = all();
    list[0].needs_login = true;
    let out = pick(&Request::Named("a".into()), &list, &on, None, &[]).unwrap_err();
    assert_eq!(out.code(), "signed_out");
}

#[test]
fn the_enabled_list_is_read_from_the_settings_in_order() {
    let dir = std::env::temp_dir().join(format!("nl-claude-account-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("settings.json");
    assert!(enabled(Some(&file)).is_empty());
    assert!(enabled(None).is_empty());
    let mut store = Settings::open(&file).unwrap();
    store
        .set("delegateClaudeAccounts", serde_json::json!(["z", "a"]))
        .unwrap();
    assert_eq!(enabled(Some(&file)), ids(&["z", "a"]));
    let _ = std::fs::remove_dir_all(&dir);
}

fn seat(id: &str, used: f64, jobs: u32) -> PoolAccount {
    PoolAccount {
        id: id.into(),
        label: format!("{id}@example.com"),
        reachable: true,
        session: Some(used),
        jobs,
        ..PoolAccount::default()
    }
}

#[test]
fn auto_spreads_over_the_accounts_by_their_live_jobs_and_says_why() {
    let accounts = vec![account("a", Some(10.0)), account("b", Some(14.0))];
    let pool = vec![seat("a", 10.0, 1), seat("b", 14.0, 0)];
    let (picked, reason) = pick_in(
        &Request::Auto,
        &accounts,
        &ids(&["a", "b"]),
        own(None),
        &[],
        &pool,
        1.0,
    )
    .unwrap();
    assert_eq!(picked.id, "b");
    assert_eq!(reason, "b@example.com: 5h 14%");
}

#[test]
fn auto_refuses_when_every_account_is_at_its_job_limit() {
    let accounts = vec![account("a", Some(75.0))];
    let pool = vec![seat("a", 75.0, 1)];
    let err = pick_in(
        &Request::Auto,
        &accounts,
        &ids(&["a"]),
        own(None),
        &[],
        &pool,
        1.0,
    )
    .unwrap_err();
    assert_eq!(err, Refusal::Busy { more: false });
    assert_eq!(err.code(), "limit_reached");
}

#[test]
fn auto_and_the_pool_pick_the_same_account() {
    let accounts = all();
    let pool: Vec<PoolAccount> = accounts
        .iter()
        .map(|a| PoolAccount {
            active: a.id == "b",
            ..seat(&a.id, a.used.unwrap(), 0)
        })
        .collect();
    let (picked, _) = pick_in(
        &Request::Auto,
        &accounts,
        &ids(&["a", "b", "c"]),
        own(None),
        &[],
        &pool,
        1.0,
    )
    .unwrap();
    let (_, best) = pool::settle(
        Tool::Claude,
        "",
        &pool,
        crate::delegate::quota::Verdict::Room,
        1.0,
    );
    assert_eq!(best.unwrap().id, picked.id);
}

#[test]
fn a_named_account_is_held_to_the_bots_caps_only_when_a_bot_asks() {
    let past_the_cap = PoolAccount {
        week: Some(72.0),
        ..seat("b", 5.0, 0)
    };
    let unread = PoolAccount {
        session: None,
        ..seat("c", 0.0, 0)
    };
    let pool = [seat("a", 10.0, 0), past_the_cap, unread];
    let named = |id: &str, caps: Caps| {
        let asker = Asker { caps, ..own(None) };
        let request = Request::Named(id.into());
        let on = ids(&["a", "b", "c"]);
        pick_in(&request, &all(), &on, asker, &[], &pool, 1.0)
            .map(|(account, _)| account.id)
            .map_err(|refusal| (refusal.code(), refusal.message()))
    };
    for id in ["a", "b", "c"] {
        assert_eq!(named(id, Caps::OWN).as_deref(), Ok(id));
    }
    assert_eq!(named("a", Caps::BOTS).as_deref(), Ok("a"));
    for id in ["b", "c"] {
        let (code, message) = named(id, Caps::BOTS).unwrap_err();
        assert_eq!(code, "limit_reached", "{id}");
        assert!(message.contains(&format!("{id}@example.com")), "{message}");
    }
}

fn failed(id: &str) -> PoolAccount {
    PoolAccount {
        login_failed: true,
        ..seat(id, 10.0, 0)
    }
}

fn refusal_of(on: &[&str], out: &[(&str, Option<f64>)], pool: &[PoolAccount]) -> Refusal {
    let out = gone(out);
    pick_in(&Request::Auto, &all(), &ids(on), own(None), &out, pool, 1.0).unwrap_err()
}

#[test]
fn a_failed_login_with_no_reset_to_wait_for_is_refused_as_signed_out() {
    let signed_out = Refusal::SignedOut(account("b", Some(20.0)));
    assert_eq!(refusal_of(&["b"], &[], &[failed("b")]), signed_out);
    let beside_a_full_one = [failed("b"), seat("c", 90.0, 0)];
    assert_eq!(
        refusal_of(&["a", "b", "c"], &[("a", Some(9.0))], &beside_a_full_one),
        signed_out
    );
}

#[test]
fn a_reset_time_is_given_only_when_no_ready_account_could_be_free_sooner() {
    let hit: &[(&str, Option<f64>)] = &[("a", Some(9.0))];
    assert_eq!(
        refusal_of(&["a", "b"], hit, &[seat("b", 90.0, 0)]),
        Refusal::AllOut {
            earliest: None,
            more: true
        }
    );
    assert_eq!(
        refusal_of(&["a", "b"], hit, &[failed("b")]),
        Refusal::AllOut {
            earliest: Some(9.0),
            more: true
        }
    );
}

fn asked(request: Request, caps: Caps, pool: &[PoolAccount]) -> Result<String, Refusal> {
    let on: Vec<String> = pool.iter().map(|row| row.id.clone()).collect();
    let asker = Asker { caps, ..own(None) };
    pick_in(&request, &all(), &on, asker, &[], pool, 1.0).map(|(account, _)| account.id)
}

#[test]
fn a_failed_login_beside_a_full_account_is_no_room_for_a_bot_not_signed_out() {
    let dead = |used| Refusal::SignedOut(account("b", Some(used)));
    let full = Refusal::AllOut {
        earliest: None,
        more: true,
    };
    let beside_a_full_one = [failed("b"), seat("c", 61.0, 0)];
    let bots = |pool: &[PoolAccount]| asked(Request::Auto, Caps::BOTS, pool);
    assert_eq!(bots(&beside_a_full_one), Err(full.clone()));
    assert_eq!(bots(&[failed("b"), failed("c")]), Err(dead(20.0)));
    let hit = gone(&[("c", None)]);
    let asker = Asker {
        caps: Caps::BOTS,
        ..own(None)
    };
    let beside_a_hit = pick_in(
        &Request::Auto,
        &all(),
        &ids(&["b", "c"]),
        asker,
        &hit,
        &[failed("b"), seat("c", 5.0, 0)],
        1.0,
    );
    assert_eq!(beside_a_hit.unwrap_err(), full);
    let own_job = [failed("b"), seat("c", 90.0, 0)];
    assert_eq!(asked(Request::Auto, Caps::OWN, &own_job), Err(dead(20.0)));
}

#[test]
fn an_account_a_bot_names_is_refused_with_a_failed_login_or_a_stored_hit() {
    let hit = crate::delegate::quota::Detected {
        label: "Week".into(),
        resets_in: Some(60.0),
    };
    let limited = PoolAccount {
        hits: vec![crate::delegate::quota_switch::ModelQuota::new(
            Tool::Claude,
            None,
            &hit,
            1.0,
        )],
        ..seat("c", 20.0, 0)
    };
    let signed_out = PoolAccount {
        signed_out: true,
        ..seat("a", 0.0, 0)
    };
    let pool = [signed_out, failed("b"), limited];
    let named = |id: &str, caps| {
        asked(Request::Named(id.into()), caps, &pool).map_err(|refusal| refusal.code())
    };
    assert_eq!(named("a", Caps::BOTS), Err("signed_out"));
    assert_eq!(named("b", Caps::BOTS), Err("signed_out"));
    assert_eq!(named("c", Caps::BOTS), Err("limit_reached"));
    for id in ["b", "c"] {
        assert_eq!(named(id, Caps::OWN).as_deref(), Ok(id));
    }
}
