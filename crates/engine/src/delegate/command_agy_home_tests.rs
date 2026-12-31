use super::*;
use crate::delegate::pool::{Pool, PoolAccount, PoolUse};

struct SeparatePools(Arc<Flow>);

impl Pool for SeparatePools {
    fn accounts(&self, tool: Tool, deadline: Instant) -> Vec<PoolAccount> {
        let mut rows = self.0.accounts(tool, deadline);
        for row in &mut rows {
            let pool = |name: &str, full: bool| PoolUse {
                session_resets_at: None,
                name: name.into(),
                session: Some(if full { 100.0 } else { 7.0 }),
                week: None,
                week_resets_at: None,
            };
            row.pools = vec![
                pool("Gemini Models", row.active),
                pool("Claude and GPT models", !row.active),
            ];
            row.session = Some(100.0);
        }
        rows
    }
}

fn separate_pools(rig: &mut Rig) -> Arc<Flow> {
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 7.0), ("second", 61.0)],
        rig,
    );
    rig.deps.pool = Some(Arc::new(SeparatePools(flow.clone())));
    flow
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn move_updates_agy_home_before_start_when_only_gemini_is_full() {
    let mut rig = ok_agy_rig();
    let flow = separate_pools(&mut rig);
    let ran = agy(&rig);
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(rig.agy.spawned().len(), 1);
    assert!(rig.agy.envs()[0]
        .iter()
        .any(|(key, value)| key == "HOME" && value.ends_with("second/home")));
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["attemptAccounts"], json!(["second"]));
    assert!(flow.accounts.switches.lock().unwrap().is_empty());
    assert_eq!(
        *flow.seat_log.lock().unwrap(),
        ["read:second", "finish:second"]
    );
    let ran = delegate(
        &rig,
        &[
            "agy",
            "--model",
            "claude-sonnet-5",
            "--timeout",
            "8",
            "--json",
            "--",
            "review",
        ],
        None,
    );
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["attemptAccounts"], json!(["first"]));
    assert!(!rig.agy.envs()[1].iter().any(|(k, _)| k == "HOME"));
    assert_eq!(flow.seat_log.lock().unwrap().len(), 2);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_private_agy_login_that_cannot_be_saved_back_fails_the_run() {
    let mut rig = ok_agy_rig();
    let flow = separate_pools(&mut rig);
    flow.save_fails.store(true, Ordering::SeqCst);
    let ran = agy(&rig);
    assert_ne!(ran.code, 0, "{}", ran.out);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["code"], json!("login_save_failed"), "{out}");
    assert_eq!(out["attemptAccounts"], json!(["second"]));
    assert_eq!(
        *flow.seat_log.lock().unwrap(),
        ["read:second", "finish:second"]
    );
    assert!(flow.accounts.switches.lock().unwrap().is_empty());
}
