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
    assert_eq!(seat(&accounts, Verdict::Room).1, Some("b".into()));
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
