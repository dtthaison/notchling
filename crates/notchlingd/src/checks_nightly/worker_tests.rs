use super::*;
use notchling_engine::checks::runner::StepResult;

#[test]
fn selected_steps_are_loaded_from_the_matching_checkout_and_reverified() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir(root.join(".notchling")).unwrap();
    let file = json!({"version":1,"sets":{"nightly":{"steps":[{"id":"fmt","run":["cargo","fmt"]},
        {"id":"heavy","machines":"linux","run":["./heavy"]}]}}});
    std::fs::write(root.join(config::CONFIG_PATH), file.to_string()).unwrap();
    std::fs::write(root.join("heavy"), "one").unwrap();
    let hash = find(&config::load(root), SET).unwrap().1.to_owned();
    let task = Task {
        pin: Pin {
            repo: "acme/demo".into(),
            commit: "a".repeat(40),
        },
        hash,
        indices: vec![1],
        machine: "oven".into(),
        manual: false,
        window: Window::default(),
    };
    assert!(approved(root, &task, "macos").is_none());
    let set = approved(root, &task, "linux").unwrap();
    assert_eq!(set.steps.len(), 1);
    assert_eq!(set.steps[0].id, "heavy");
    std::fs::write(root.join("heavy"), "two").unwrap();
    assert!(approved(root, &task, "linux").is_none());
}

#[test]
fn only_the_origin_can_take_the_crash_as_a_result_and_ack_drops_it() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = root.join("fuzz/artifacts/parse");
    std::fs::create_dir_all(&dir).unwrap();
    let input = b"case-345";
    std::fs::write(dir.join("crash-abc"), input).unwrap();
    std::fs::write(dir.join("corpus"), "other").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("corpus"), dir.join("crash-link")).unwrap();
    std::fs::create_dir(root.join("mutants.out")).unwrap();
    std::fs::write(
        root.join("mutants.out/missed.txt"),
        "src/a.rs:3:4: replace foo -> bool with false",
    )
    .unwrap();
    let result = RunResult {
        set: SET.into(),
        verdict: Verdict::Fail,
        ms: 3,
        sandboxed: true,
        network: false,
        steps: vec![StepResult {
            id: "mutants".into(),
            layer: None,
            verdict: Verdict::Fail,
            ms: 3,
            exit: Some(1),
            output: format!(
                "MISSED   src/a.rs:3:4: replace foo -> bool with true\n{}",
                base64(input)
            ),
            output_cut: false,
        }],
    };
    let finished = collect(root, "hash", &result);
    assert_eq!(finished.crashes.len(), 1);
    assert_eq!(finished.summary["findings"].as_array().unwrap().len(), 2);
    assert!(!finished.summary.to_string().contains(&base64(input)));
    let worker = Worker::default();
    worker.lock().insert(
        "j".into(),
        Entry {
            owner: "own".into(),
            start: now_ms(),
            result: Some(finished),
        },
    );
    let take = json!({"job":"j","crash":sha256_hex(input),"offset":0});
    assert!(worker.query("other", &take, false).is_err());
    assert_eq!(
        worker.query("own", &take, false).unwrap()["data"],
        base64(input)
    );
    worker
        .query("own", &json!({"job":"j","ack":true}), false)
        .unwrap();
    assert!(worker.query("own", &take, false).is_err());
}
