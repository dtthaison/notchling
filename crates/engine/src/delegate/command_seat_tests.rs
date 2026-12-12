use super::*;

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
