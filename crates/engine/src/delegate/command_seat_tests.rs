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
