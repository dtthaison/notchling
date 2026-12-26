use super::*;

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_busy_private_seat_sends_the_run_to_the_next_seat_at_once() {
    let mut rig = agy_rig();
    let _flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 61.0), ("second", 7.0), ("third", 8.0)],
        &mut rig,
    );
    let _gate = crate::delegate::quota_switch::try_gate(
        &rig.deps
            .quota
            .as_ref()
            .unwrap()
            .dir
            .join("agy-delegates/second"),
        Tool::Agy,
        true,
    )
    .unwrap();
    let started = Instant::now();
    let ran = agy(&rig);
    assert_eq!(ran.code, 0, "{}", ran.out);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["retriedOn"], "third");
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
}

#[test]
fn runs_started_together_take_different_seats() {
    let mut rig = agy_rig();
    let _flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 100.0), ("second", 7.0), ("third", 8.0)],
        &mut rig,
    );
    let mut options = rig.options(Tool::Agy, "review");
    options.model = Some(MODEL.into());
    let deadline = Instant::now() + WAIT;
    let prepare = || {
        crate::delegate::command::quota_run::prepare(&options, &rig.deps, deadline)
            .and_then(|prepared| prepared.account_id().map(|id| (id, prepared)))
            .unwrap()
    };
    let one = prepare();
    let two = prepare();
    let three = prepare();
    assert_eq!(one.0, "second");
    assert_eq!(two.0, "third", "the seat another run took is passed over");
    assert_eq!(three.0, "second", "every seat is taken: wait for the best");
    drop(one);
    assert_eq!(prepare().0, "second");
}

struct ActiveOff;

impl crate::delegate::pool::Pool for ActiveOff {
    fn accounts(&self, _: Tool, _: Instant) -> Vec<crate::delegate::pool::PoolAccount> {
        use crate::delegate::pool::{PoolAccount, UNNAMED};
        vec![
            PoolAccount {
                id: UNNAMED.into(),
                active: true,
                ..PoolAccount::default()
            },
            PoolAccount {
                id: "acct-b".into(),
                label: "b***@e***.com".into(),
                reachable: true,
                session: Some(7.0),
                ..PoolAccount::default()
            },
        ]
    }
}

impl QuotaSwitch for ActiveOff {
    fn current(&self, _: Tool, _: Instant) -> Option<AccountQuota> {
        Some(AccountQuota {
            account: crate::delegate::pool::UNNAMED.into(),
            hits: Vec::new(),
        })
    }

    fn report(&self, _: Tool, _: Report, _: Instant) -> Progress {
        Progress::Ignored
    }
}

#[test]
fn an_active_account_that_is_off_sends_the_job_to_the_one_that_is_on() {
    for tool in [Tool::Agy, Tool::Codex] {
        let mut rig = agy_rig();
        rig.deps.quota = Some(Source {
            dir: rig.root.join("quota"),
            clock: || NOW as f64,
        });
        rig.deps.pool = Some(Arc::new(ActiveOff));
        rig.deps.quota_switch = Some(Arc::new(ActiveOff));
        let mut options = rig.options(tool, "review");
        options.model = (tool == Tool::Agy).then(|| MODEL.into());
        let prepared = crate::delegate::command::quota_run::prepare(
            &options,
            &rig.deps,
            Instant::now() + WAIT,
        )
        .unwrap();
        assert_eq!(prepared.account_id().as_deref(), Some("acct-b"), "{tool:?}");
        assert!(prepared.choice.private && !prepared.choice.no_room);
        assert!(
            prepared.choice.skipped.is_empty(),
            "{:?}",
            prepared.choice.skipped
        );
    }
}
