use super::*;

const NOW: f64 = 1_794_400_000.0;
const DAY: f64 = 86_400.0;

fn account(id: &str, session: f64, week: f64, resets_in: Option<f64>) -> PoolAccount {
    PoolAccount {
        id: id.into(),
        label: format!("{id}@example.invalid"),
        reachable: true,
        session: Some(session),
        week: Some(week),
        week_resets_at: resets_in.map(|secs| NOW + secs),
        ..PoolAccount::default()
    }
}

fn unread(id: &str) -> PoolAccount {
    PoolAccount {
        session: None,
        week: None,
        unread: true,
        ..account(id, 0.0, 0.0, None)
    }
}

fn with_opus_week(used: f64, account: PoolAccount) -> PoolAccount {
    PoolAccount {
        model_weeks: vec![ModelWeek {
            model: "opus".into(),
            used,
        }],
        ..account
    }
}

fn claimed(accounts: &[PoolAccount], model: &str, caps: Caps) -> Option<Seat> {
    let caller = accounts.iter().find(|a| a.active).map(|a| a.id.as_str());
    let asker = Asker {
        caller,
        model,
        caps,
    };
    rank_main_last(Tool::Claude, accounts, asker, NOW).best
}

fn id_of(seat: Option<Seat>) -> Option<String> {
    seat.map(|seat| seat.id)
}

#[test]
fn a_job_with_no_known_model_counts_every_models_own_week() {
    let accounts = [
        with_opus_week(100.0, account("b", 5.0, 30.0, Some(2.0 * DAY))),
        account("c", 5.0, 5.0, Some(6.0 * DAY)),
    ];
    for model in ["", "default", "claude-opus-5-6"] {
        for caps in [Caps::OWN, Caps::BOTS] {
            let taken = id_of(claimed(&accounts, model, caps));
            assert_eq!(taken.as_deref(), Some("c"), "{model:?}");
        }
        let (_, seat) = settle(Tool::Claude, model, &accounts, Verdict::Room, NOW);
        assert_eq!(id_of(seat).as_deref(), Some("c"), "{model:?}");
    }
    let sonnet = id_of(claimed(&accounts, "claude-sonnet-5-6", Caps::OWN));
    assert_eq!(sonnet.as_deref(), Some("b"));
}

#[test]
fn a_bot_never_gets_an_account_nothing_is_known_about() {
    let main = PoolAccount {
        active: true,
        ..account("a", 10.0, 10.0, None)
    };
    let free_main = [main.clone(), unread("c")];
    let bot = id_of(claimed(&free_main, "", Caps::BOTS));
    assert_eq!(bot.as_deref(), Some("a"));
    let past_cap = [account("b", 10.0, 72.0, None), unread("c")];
    assert_eq!(id_of(claimed(&past_cap, "", Caps::BOTS)), None);
    assert_eq!(id_of(claimed(&[unread("c")], "", Caps::BOTS)), None);
}

#[test]
fn an_unread_account_stays_the_last_choice_for_the_users_own_job() {
    let known = [account("b", 10.0, 72.0, None), unread("c")];
    let own = id_of(claimed(&known, "", Caps::OWN));
    assert_eq!(own.as_deref(), Some("b"));
    let alone = id_of(claimed(&[unread("c")], "", Caps::OWN));
    assert_eq!(alone.as_deref(), Some("c"));
}

#[test]
fn an_account_with_no_five_hour_window_open_still_has_room_for_a_bot() {
    let idle = PoolAccount {
        session: None,
        ..account("b", 0.0, 20.0, None)
    };
    let taken = id_of(claimed(&[idle], "", Caps::BOTS));
    assert_eq!(taken.as_deref(), Some("b"));
}

#[test]
fn the_reason_shows_the_week_the_job_is_counted_by() {
    let accounts = [with_opus_week(
        80.0,
        account("b", 5.0, 30.0, Some(2.0 * DAY)),
    )];
    let reason = |model: &str| {
        claimed(&accounts, model, Caps::OWN)
            .map(|seat| seat.reason)
            .unwrap_or_default()
    };
    for model in ["", "claude-opus-5-6"] {
        let why = reason(model);
        assert!(why.contains("week 80%"), "{model:?}: {why}");
    }
    let why = reason("claude-sonnet-5-6");
    assert!(why.contains("week 30%"), "{why}");
}
