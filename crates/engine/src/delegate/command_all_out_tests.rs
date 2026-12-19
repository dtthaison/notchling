use super::*;

#[test]
fn agy_refuses_before_launch_when_every_account_is_out_of_the_pool() {
    let mut rig = ok_agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 4.0), ("second", 4.0)],
        &mut rig,
    );
    for account in ["first", "second"] {
        flow.record(account, quota::detect(LINE).unwrap());
    }
    let ran = delegate(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--timeout",
            "8",
            "--json",
            "--",
            "review",
        ],
        None,
    );
    assert_eq!(ran.code, 1, "{}", ran.out);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    let error = out["error"].as_str().unwrap();
    assert!(error.contains("Gemini Models"), "{error}");
    assert!(
        error.contains("every account is out of quota, resets in 4h 41m"),
        "{error}"
    );
    assert!(rig.agy.spawned().is_empty());
    assert!(flow.accounts.switches.lock().unwrap().is_empty());
}

#[test]
fn agy_still_runs_when_one_account_has_room_in_the_pool() {
    let mut rig = ok_agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 4.0), ("second", 4.0)],
        &mut rig,
    );
    flow.record("second", quota::detect(LINE).unwrap());
    let ran = delegate(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--timeout",
            "8",
            "--json",
            "--",
            "review",
        ],
        None,
    );
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(rig.agy.spawned().len(), 1);
}
