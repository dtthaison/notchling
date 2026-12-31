use super::*;

fn failing_agy(before: impl Fn() + Send + Sync + 'static) -> AcpFake {
    let answers = agy_responder(String::new);
    AcpFake::with_responder(Arc::new(move |message: &Value, handle: &FakeHandle| {
        if message["method"].as_str() == Some("session/prompt") {
            before();
            handle.push(&json!({"jsonrpc": "2.0", "id": message["id"],
                "error": {"code": -32000, "message": "the build broke"}}));
        } else {
            answers(message, handle);
        }
    }))
}

fn failed(rig: &Rig) -> Value {
    let ran = agy(rig);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert!(
        out["error"].as_str().unwrap().contains("the build broke"),
        "{}",
        ran.out
    );
    out
}

fn reading(percent: f64) -> quota::Quota {
    quota::Quota {
        fetched: NOW as f64,
        signed_in: true,
        reached: None,
        pools: vec![quota::Pool {
            name: "Gemini Models".into(),
            windows: vec![quota::Window {
                label: "5h".into(),
                percent,
                resets_at: None,
                projected: false,
            }],
        }],
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn the_active_accounts_limit_says_nothing_about_a_job_on_another_seat() {
    let mut rig = rig(failing_agy(|| {}));
    let _flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 100.0), ("second", 7.0)],
        &mut rig,
    );
    let source = rig.deps.quota.as_ref().unwrap();
    quota::save(&source.dir, "antigravity", &reading(100.0));
    let out = failed(&rig);
    assert_eq!(out["account"], "second", "{out}");
    assert!(out["limitUsedUp"].is_null(), "{out}");
}

#[test]
fn a_limit_close_to_full_does_not_prove_it_stopped_the_job() {
    let dir = Arc::new(Mutex::new(None::<std::path::PathBuf>));
    let filled = dir.clone();
    let mut rig = rig(failing_agy(move || {
        let dir = filled.lock().unwrap().clone().unwrap();
        quota::save(&dir, "antigravity", &reading(96.0));
    }));
    let _flow = Flow::new(
        Tool::Agy,
        LimitMode::Notify,
        vec![("first", 11.0)],
        &mut rig,
    );
    *dir.lock().unwrap() = Some(rig.deps.quota.as_ref().unwrap().dir.clone());
    let out = failed(&rig);
    assert!(out["limitUsedUp"].is_null(), "{out}");
}

#[test]
fn a_hit_the_seats_newer_reading_overrules_does_not_stop_a_job() {
    let mut rig = rig(failing_agy(|| {}));
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::Notify,
        vec![("first", 11.0)],
        &mut rig,
    );
    flow.accounts.now.store(NOW - 300, Ordering::SeqCst);
    flow.record("first", quota::detect(LINE).unwrap());
    save_room_reading(&rig, (NOW - 60) as f64);
    flow.accounts.now.store(NOW, Ordering::SeqCst);
    let out = failed(&rig);
    assert!(out["limitUsedUp"].is_null(), "{out}");
}

#[test]
fn a_job_its_own_output_says_hit_a_limit_is_marked() {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(crate::delegate::deps::ClaudeTarget {
        account: "acct-1".into(),
        email: "b***@x***.com".into(),
        masked: true,
        config_dir: Some("lanes/b".into()),
        job: "job-1".into(),
        reason: None,
    });
    rig.claude.push(
        FakeRun::ok(&[
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"result":"You've hit your weekly limit"}"#,
        ])
        .exiting(1),
    );
    let ran = delegate(
        &rig,
        &["claude", "--no-checks", "--json", "--", "review"],
        None,
    );
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["limitUsedUp"], true, "{out}");
}
