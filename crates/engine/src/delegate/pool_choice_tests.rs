use super::super::Caps;
use super::*;

const NOW: f64 = 1_798_700_000.0;
const DAY: f64 = 86_400.0;

fn account(id: &str, week: f64, resets_in_days: f64) -> PoolAccount {
    PoolAccount {
        id: id.into(),
        label: id.into(),
        reachable: true,
        session: Some(5.0),
        week: Some(week),
        week_resets_at: Some(NOW + resets_in_days * DAY),
        ..PoolAccount::default()
    }
}

fn asker(caps: Caps) -> Asker<'static> {
    Asker {
        caller: Some("main"),
        model: "opus",
        caps,
    }
}

fn best(accounts: &[PoolAccount], caps: Caps) -> Option<String> {
    rank(Tool::Claude, accounts, asker(caps), NOW)
        .best
        .map(|seat| seat.id)
}

#[test]
fn the_main_account_is_used_while_the_chat_still_has_its_room() {
    let second = account("second", 20.0, 4.0);
    let main = |week: f64| account("main", week, 1.0);
    assert_eq!(
        best(&[main(40.0), second.clone()], Caps::OWN).as_deref(),
        Some("main")
    );
    assert_eq!(
        best(&[main(69.0), second], Caps::OWN).as_deref(),
        Some("second")
    );
    assert_eq!(best(&[main(69.0)], Caps::OWN), None);
}

#[test]
fn a_bot_uses_what_would_be_lost_past_the_old_fixed_mark() {
    let accounts = [account("late", 10.0, 6.0), account("soon", 80.0, 0.5)];
    assert_eq!(best(&accounts, Caps::BOTS).as_deref(), Some("soon"));
    let mut unread = account("unread", 0.0, 1.0);
    unread.session = None;
    unread.week = None;
    assert_eq!(best(&[unread.clone()], Caps::BOTS), None);
    assert_eq!(best(&[unread], Caps::OWN).as_deref(), Some("unread"));
}

#[test]
fn what_stands_in_the_way_is_told() {
    let full = account("full", 90.0, 2.0);
    let ranking = rank(Tool::Claude, &[full], asker(Caps::OWN), NOW);
    assert_eq!(ranking.next_reset, Some(NOW + 2.0 * DAY));
    assert!(!ranking.capped && !ranking.only_off);
    let mut busy = account("busy", 75.0, 2.0);
    busy.jobs = 1;
    assert!(rank(Tool::Claude, &[busy], asker(Caps::OWN), NOW).capped);
    let mut off = account("off", 0.0, 2.0);
    off.off = true;
    assert!(rank(Tool::Claude, &[off], asker(Caps::OWN), NOW).only_off);
}
