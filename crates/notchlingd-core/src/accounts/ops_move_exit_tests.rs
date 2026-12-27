use super::*;

const SHORT: Duration = Duration::from_millis(40);
const OTHER_JOB: &str = "9f8e7d6c";
const NO_LANE: &str = "a3a3:0303";

fn session_file(dir: &Path) -> PathBuf {
    dir.join("sessions")
        .join(format!("{}.json", std::process::id()))
}

fn exits_after(m: &Moving, delay: Duration) {
    let file = session_file(&m.lane);
    m.on_run(move |ran| {
        if ran.starts_with("claude stop") {
            let file = file.clone();
            std::thread::spawn(move || {
                std::thread::sleep(delay);
                std::fs::remove_file(file).unwrap();
            });
        }
    });
}

fn starts_elsewhere(m: &Moving, stopped: &str, conversation: &str) {
    let file = session_file(&m.main);
    let stop = format!("claude stop {stopped}");
    let session = json!({"pid": std::process::id(), "sessionId": conversation, "jobId": OTHER_JOB});
    m.on_run(move |ran| {
        if ran == stop {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, session.to_string()).unwrap();
        }
    });
}

fn told(done: &Value) -> String {
    done["notMoved"].as_str().unwrap().to_string()
}

#[test]
fn a_session_that_exits_a_moment_after_its_stop_still_moves() {
    let m = Moving::new("exit-late", json!([]));
    m.just_moved();
    m.runs(JOB);
    exits_after(&m, SHORT);
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
    let began = std::time::Instant::now();
    let done = m.move_all().unwrap();
    assert_eq!(done["moved"], json!([CONVERSATION]), "{done}");
    assert_eq!(done["errors"], json!({}), "{done}");
    assert_eq!(done["closedLane"], "b", "{done}");
    assert_eq!(m.ran(), [stop(JOB), start(CONVERSATION, false)]);
    assert!(!m.lane.exists());
    assert!(
        began.elapsed() < crate::acting_ops::EXIT_WAIT,
        "it ends at once"
    );
}

#[test]
fn a_session_that_does_not_exit_in_time_holds_its_lane_and_is_named_once() {
    let m = Moving::new("exit-never", json!([]));
    m.just_moved();
    m.runs(JOB);
    m.acting.set_exit_wait(SHORT);
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    let done = m.move_all().unwrap();
    assert_eq!(done["closedLane"], Value::Null, "{done}");
    assert_eq!(done["moved"], json!([]), "{done}");
    let told = told(&done);
    assert!(told.contains("still running: fix the build"), "{told}");
    assert!(told.contains("resume it in Chat"), "{told}");
    assert!(!told.contains("were started again"), "{told}");
    let detail = done["errors"]["accounts"].as_str().unwrap();
    assert_eq!(detail.matches("lane still has sessions").count(), 1);
    assert_eq!(detail, told);
    let own = done["errors"][CONVERSATION].as_str().unwrap();
    assert!(own.contains("told to stop"), "{own}");
    assert_eq!(m.ran(), [stop(JOB)]);
    m.untouched();
}

#[test]
fn sessions_of_one_move_are_waited_for_side_by_side() {
    let m = Moving::new("exit-beside", json!([]));
    let wait = Duration::from_millis(400);
    m.runs(JOB);
    m.acting.set_exit_wait(wait);
    let jobs = vec![JOB.to_string(); 5];
    let began = std::time::Instant::now();
    let left = m
        .acting
        .still_exiting(jobs.clone(), crate::acting_ops::EXIT_WAIT);
    assert_eq!(left, jobs);
    assert!(began.elapsed() >= wait);
    assert!(began.elapsed() < wait * 4, "{:?}", began.elapsed());
}

#[test]
fn a_session_still_exiting_never_gets_a_second_start_on_the_main_login() {
    let m = Moving::new("exit-main", json!([]));
    m.just_moved();
    m.runs(JOB);
    m.acting.set_exit_wait(SHORT);
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    let done = m
        .call(ops::ACCOUNTS_MOVE_ALL, json!({"target": null}))
        .unwrap();
    assert_eq!(done["moved"], json!([]), "{done}");
    let own = done["errors"][CONVERSATION].as_str().unwrap();
    assert!(own.contains("resume it in Chat"), "{own}");
    assert_eq!(m.ran(), [stop(JOB)]);
}

#[test]
fn a_session_of_another_lane_that_runs_again_is_not_started_after_a_failed_switch() {
    let m = Moving::new("exit-other-lane", json!([]));
    let other = m.w.d.0.join("home/.claude-lanes/c");
    std::fs::create_dir_all(&other).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(m.main.join("projects"), other.join("projects")).unwrap();
    std::fs::write(
        m.w.d.0.join("data/lanes.json"),
        json!([
            {"name": "b", "path": m.lane, "accountID": ID2, "email": "two@example.com"},
            {"name": "c", "path": other, "accountID": NO_LANE, "email": "three@example.com"}
        ])
        .to_string(),
    )
    .unwrap();
    m.chain.put(SAVED_SERVICE, ID2, "{}");
    m.talked(SECOND);
    m.job(
        &other,
        SECOND_JOB,
        SECOND,
        "working",
        "2026-12-24T14:36:21Z",
    );
    starts_elsewhere(&m, SECOND_JOB, SECOND);
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    let done = m.move_all().unwrap();
    assert_eq!(done["closedLane"], "b", "{done}");
    assert!(told(&done).contains("couldn't be switched"), "{done}");
    let ran: Vec<String> = m.ran().into_iter().map(|(command, _)| command).collect();
    assert_eq!(ran, [stop(SECOND_JOB).0], "never a second time");
}

#[test]
fn the_conversation_that_would_go_on_is_the_one_checked() {
    let m = Moving::new("exit-cleared", json!([]));
    m.talked(SECOND);
    m.job(
        &m.lane,
        JOB,
        CONVERSATION,
        "working",
        "2026-12-24T14:36:20Z",
    );
    let file = m.lane.join("jobs").join(JOB).join("state.json");
    let mut state: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    state["resumeSessionId"] = json!(SECOND);
    std::fs::write(&file, state.to_string()).unwrap();
    let to = json!({"target": NO_LANE});
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
    m.call(ops::ACCOUNTS_MOVE_ALL, to.clone()).unwrap();
    let whole = [stop(JOB), start(SECOND, true)];
    assert_eq!(m.ran(), whole, "it goes on with the newer conversation");
    starts_elsewhere(&m, JOB, SECOND);
    m.fake.push_output(Ok(LaunchOutput::ok("")));
    let done = m.call(ops::ACCOUNTS_MOVE_ALL, to).unwrap();
    assert!(!told(&done).contains("started again"), "{done}");
    assert_eq!(m.ran()[whole.len()..], [stop(JOB)]);
}

#[test]
fn one_session_starts_elsewhere_only_once_its_process_is_gone() {
    for (tag, by_model) in [("exit-one-move", false), ("exit-one-model", true)] {
        let mut listed = as_listed_after_the_move();
        listed[0]["transcriptPath"] = json!(format!("{CONVERSATION}.jsonl"));
        let m = Moving::new(tag, listed);
        m.just_moved();
        m.runs(JOB);
        let work = m.w.d.0.join("work");
        let trust = json!({"projects": {work.to_str().unwrap(): {"hasTrustDialogAccepted": true}}});
        std::fs::write(m.w.d.0.join("home/.claude.json"), trust.to_string()).unwrap();
        let go = || match by_model {
            true => m
                .acting
                .resume_session(&json!({"id": CONVERSATION, "model": "opus"})),
            false => m.acting.call(
                &app(),
                ops::SESSION_MOVE,
                &json!({"id": CONVERSATION, "to_config_dir": m.main}),
            ),
        };
        let starts = || {
            let commands = m.fake.commands();
            let starts = commands.iter().filter(|c| c.argv.contains(&"--bg".into()));
            starts.count()
        };
        m.acting.set_exit_wait(SHORT);
        let e = go().unwrap_err();
        assert!(e.message.contains("resume it in Chat"), "{tag}: {e:?}");
        assert_eq!(starts(), 0, "{tag}: it still runs");
        m.acting.set_exit_wait(crate::acting_ops::EXIT_WAIT);
        exits_after(&m, SHORT);
        m.fake.push_output(Ok(LaunchOutput::ok("")));
        m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
        assert_eq!(go().unwrap()["jobId"], OTHER_JOB, "{tag}");
        assert!(!session_file(&m.lane).exists(), "{tag}");
        assert_eq!(starts(), 1, "{tag}");
    }
}

fn with_an_outbox(m: &Moving) {
    let outbox = crate::outbox_ops::OutboxOps::new(
        Arc::new(notchling_engine::outbox::OutboxStore::in_memory_for_tests()),
        Arc::default(),
        m.acting.roots.clone(),
        m.acting.acting_switch(),
        m.w.room.clone(),
        None,
    );
    m.acting.attach_outbox(Arc::new(outbox));
}

#[test]
fn the_stop_of_a_move_all_stays_with_the_job_it_stopped() {
    let same = format!("backgrounded · {JOB} (idle)\n");
    for (tag, says, stays) in [("new", NEW_JOB, true), ("same", same.as_str(), false)] {
        let m = Moving::new(&format!("stop-{tag}"), as_listed_before_the_move());
        with_an_outbox(&m);
        m.just_moved();
        m.fake.push_output(Ok(LaunchOutput::ok("")));
        m.fake.push_output(Ok(LaunchOutput::ok(says)));
        let done = m.move_all().unwrap();
        assert_eq!(done["moved"], json!([CONVERSATION]), "{tag}: {done}");
        assert_eq!(m.acting.saved_stop(JOB).is_some(), stays, "{tag}");
        assert_eq!(m.acting.saved_stop("9f8e7d6c"), None, "{tag}");
    }
}

#[test]
fn a_move_all_does_not_begin_while_a_session_of_it_is_being_started() {
    let m = Moving::new("starts", as_listed_before_the_move());
    m.just_moved();
    let refused = m.acting.respawn_guarded(JOB, || m.move_all().unwrap_err());
    assert_eq!(refused.data.unwrap()["reason"], "moving");
    assert_eq!(m.fake.commands().len(), 0);
    m.untouched();
}

#[test]
fn a_move_all_whose_stop_fails_for_a_session_that_does_not_run_saves_no_stop() {
    let m = Moving::new("stop-fails", as_listed_before_the_move());
    with_an_outbox(&m);
    m.just_moved();
    m.fake
        .push_output(Ok(LaunchOutput::failed(1, "No such job")));
    m.fake.push_output(Ok(LaunchOutput::ok(NEW_JOB)));
    m.move_all().unwrap();
    assert_eq!(m.ran()[0], stop(JOB));
    assert_eq!(m.acting.saved_stop(JOB), None);
}
