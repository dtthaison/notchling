use super::*;
use crate::checks::runner::StepResult;

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-evals-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    dir
}

const GOOD: &str = r#"{
  "task": "Add a parser for the header line.",
  "start": "main",
  "subject": ".claude/rules/no-comments.md",
  "grade": { "set": "fast", "measure": [ { "id": "comments", "step": "count" } ] },
  "fakes": ["tests/fakes"],
  "network": false,
  "trials": 5,
  "colour": "blue"
}"#;

fn step(id: &str, verdict: RunVerdict, output: &str) -> StepResult {
    StepResult {
        id: id.to_string(),
        layer: None,
        verdict,
        exit: Some(if verdict == RunVerdict::Pass { 0 } else { 1 }),
        ms: 1,
        output: output.to_string(),
        output_cut: false,
    }
}

fn result(steps: Vec<StepResult>) -> RunResult {
    let verdict = crate::checks::runner::overall(&steps);
    RunResult {
        set: "fast".to_string(),
        verdict,
        ms: 2,
        sandboxed: true,
        network: false,
        steps,
    }
}

fn trial(arm: Arm, n: u32, pass: bool, tokens: u64, prints: &[&str]) -> Trial {
    Trial {
        arm: Some(arm),
        n,
        pass,
        tokens: Some(tokens),
        secs: 10.0,
        prints: prints.iter().map(|p| p.to_string()).collect(),
        ..Trial::default()
    }
}

fn arms(with_pass: u32, without_pass: u32, n: u32, without_prints: &[&str]) -> Vec<Trial> {
    let mut out = Vec::new();
    for i in 0..n {
        out.push(trial(Arm::With, i, i < with_pass, 1_000, &[]));
        let pass = i < without_pass;
        let prints: &[&str] = if pass { &[] } else { without_prints };
        out.push(trial(Arm::Without, i, pass, 1_000, prints));
    }
    out
}

#[test]
fn an_eval_file_parses_with_defaults_and_reports_unknown_keys() {
    let eval = parse("no-comments", GOOD).unwrap();
    assert_eq!(eval.start, "main");
    assert_eq!(eval.subject, ".claude/rules/no-comments.md");
    assert_eq!(eval.grade_set.as_deref(), Some("fast"));
    assert_eq!(eval.measure[0].step, "count");
    assert_eq!(eval.trials, 5);
    assert_eq!(eval.unknown, vec!["colour".to_string()]);
    assert!(eval.checked());
    let plain = parse(
        "x",
        r#"{"task":"t","subject":"CLAUDE.md","grade":{"set":"fast"}}"#,
    )
    .unwrap();
    assert_eq!(plain.start, "HEAD");
    assert_eq!(plain.trials, DEFAULT_TRIALS);
}

#[test]
fn bad_eval_files_are_refused() {
    let cases = [
        (
            "Bad Id",
            r#"{"task":"t","subject":"a.md","grade":{"set":"fast"}}"#,
        ),
        ("x", r#"{"subject":"a.md","grade":{"set":"fast"}}"#),
        (
            "x",
            r#"{"task":"t","subject":"../a.md","grade":{"set":"fast"}}"#,
        ),
        (
            "x",
            r#"{"task":"t","subject":"/etc/a.md","grade":{"set":"fast"}}"#,
        ),
        (
            "x",
            r#"{"task":"t","subject":"a.md","grade":{"set":"fast"},"network":true}"#,
        ),
        (
            "x",
            r#"{"task":"t","subject":"a.md","grade":{"set":"fast"},"trials":0}"#,
        ),
        (
            "x",
            r#"{"task":"t","subject":"a.md","grade":{"set":"fast"},"trials":21}"#,
        ),
        (
            "x",
            r#"{"task":"t","subject":"a.md","start":"--upload-pack=x","grade":{"set":"fast"}}"#,
        ),
        ("x", r#"{"task":"t","subject":"a.md"}"#),
        (
            "x",
            r#"{"task":"t","subject":"a.md","grade":{"set":"fast","measure":[{"id":"m"}]}}"#,
        ),
        ("x", r#"["not an object"]"#),
    ];
    for (id, text) in cases {
        assert!(parse(id, text).is_err(), "{id} {text}");
    }
}

#[test]
fn a_judge_alone_is_judged_not_checked() {
    let eval = parse(
        "prose",
        r#"{"task":"t","subject":"a.md","judge":{"model":"x"}}"#,
    )
    .unwrap();
    assert!(eval.judged);
    assert!(!eval.checked());
    let trials = arms(5, 0, 5, &["clippy:needless_borrow"]);
    assert_eq!(decide(&trials, false), (Verdict::Unclear, None));
}

#[test]
fn discover_lists_every_eval_folder_in_order() {
    let root = temp("discover");
    for (id, text) in [("b-two", GOOD), ("a-one", GOOD), ("c-bad", "{")] {
        let dir = root.join(DIR).join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(EVAL_FILE), text).unwrap();
    }
    std::fs::create_dir_all(root.join(DIR).join("d-empty")).unwrap();
    let found = discover(&root);
    let ids: Vec<&str> = found.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, vec!["a-one", "b-two", "c-bad"]);
    assert!(found[2].error.is_some());
    assert_eq!(find(&root, "a-one").unwrap().id, "a-one");
    assert!(find(&root, "d-empty").is_err());
    assert!(find(&root, "../x").is_err());
}

#[test]
fn arms_differ_only_by_the_subject_and_never_carry_user_rules() {
    let home = temp("arm-home");
    let user = home.join(".claude");
    std::fs::create_dir_all(user.join("rules")).unwrap();
    std::fs::write(user.join("CLAUDE.md"), "USER RULE: always say hi").unwrap();
    std::fs::write(user.join("rules").join("mine.md"), "USER RULE: mine").unwrap();
    let project = temp("arm-project");
    std::fs::create_dir_all(project.join(".claude/rules")).unwrap();
    std::fs::write(project.join(".claude/rules/no-comments.md"), "No comments.").unwrap();
    let body = read_subject(&project, ".claude/rules/no-comments.md").unwrap();
    let with = temp("arm-with");
    let without = temp("arm-without");
    std::fs::create_dir_all(without.join(".claude/rules")).unwrap();
    std::fs::write(without.join(".claude/rules/no-comments.md"), "No comments.").unwrap();
    prepare(&with, Arm::With, ".claude/rules/no-comments.md", &body).unwrap();
    prepare(
        &without,
        Arm::Without,
        ".claude/rules/no-comments.md",
        &body,
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(with.join(".claude/rules/no-comments.md")).unwrap(),
        "No comments."
    );
    assert!(!without.join(".claude/rules/no-comments.md").exists());
    prepare(
        &without,
        Arm::Without,
        ".claude/rules/no-comments.md",
        &body,
    )
    .unwrap();
    assert!(prepare(&with, Arm::With, "../escape.md", &body).is_err());
    for folder in [&with, &without] {
        std::fs::write(folder.join("task.md"), "Add a parser.").unwrap();
        let args = trial_args("opus", "high", folder, &folder.join("task.md"), "eval x");
        assert_eq!(args[0], "claude");
        assert!(args.contains(&"--clean".to_string()));
        assert!(args.contains(&"--no-checks".to_string()));
        let joined = args.join(" ");
        assert!(!joined.contains(&home.display().to_string()));
        assert!(!joined.contains("USER RULE"));
        let parsed =
            notchling_engine::delegate::options::parse(&args, folder, Some(&home)).unwrap();
        assert!(parsed.clean);
        assert_eq!(parsed.options.folder, folder.display().to_string());
    }
    let mut rig = notchling_engine::delegate::test_support::rig(
        notchling_engine::tools::acp::fake::FakeSpawner::new(),
    );
    rig.deps.clean = true;
    let options = rig.options(notchling_engine::delegate::options::Tool::Claude, "do it");
    let spec = notchling_engine::delegate::claude_run::spec_with(
        &options,
        &rig.deps,
        PathBuf::from("/fake/claude"),
        Vec::<String>::new(),
    );
    let at = spec
        .args
        .iter()
        .position(|a| a == "--setting-sources")
        .unwrap();
    assert!(!spec.args[at + 1].split(',').any(|s| s == "user"));
    assert!(spec.args.contains(&"--strict-mcp-config".to_string()));
    let refused = notchling_engine::delegate::options::parse(
        &["codex".to_string(), "--clean".to_string(), "go".to_string()],
        &with,
        None,
    );
    assert!(refused.is_err());
}

#[test]
fn grading_is_deterministic() {
    let failed = result(vec![
        step(
            "clippy",
            RunVerdict::Fail,
            "warning: needless borrow\n --> src/a.rs:3:9\n  = note: `#[deny(clippy::needless_borrow)]` on by default\n",
        ),
        step("count", RunVerdict::Pass, "comments added: 7\n"),
    ]);
    let measures = vec![Measure {
        id: "comments".to_string(),
        step: "count".to_string(),
    }];
    let first = grade(&failed, &measures);
    for _ in 0..5 {
        assert_eq!(grade(&failed.clone(), &measures), first);
    }
    assert!(!first.pass);
    assert_eq!(first.prints, vec!["clippy:needless_borrow".to_string()]);
    assert_eq!(first.measures.get("comments"), Some(&7));
    let passed = result(vec![step("count", RunVerdict::Pass, "0 comments\n")]);
    let graded = grade(&passed, &measures);
    assert!(graded.pass);
    assert!(graded.prints.is_empty());
    assert_eq!(graded.measures.get("comments"), Some(&0));
}

#[test]
fn verdict_thresholds() {
    let print = &["clippy:needless_borrow"];
    let other = &["cargo-test:parse::empty"];
    assert_eq!(decide(&arms(5, 3, 5, other), true), (Verdict::Keep, None));
    assert_eq!(
        decide(&arms(5, 4, 5, other), true),
        (Verdict::Unclear, None)
    );
    assert_eq!(decide(&arms(3, 3, 5, other), true), (Verdict::Drop, None));
    assert_eq!(
        decide(&arms(2, 4, 5, other), true),
        (Verdict::Harmful, None)
    );
    assert_eq!(
        decide(&arms(4, 5, 5, other), true),
        (Verdict::Unclear, None)
    );
    assert_eq!(
        decide(&arms(0, 5, 5, other), true),
        (Verdict::Harmful, None)
    );
    assert_eq!(
        decide(&arms(1, 5, 4, other), true),
        (Verdict::Unclear, None)
    );
    assert_eq!(
        decide(&arms(5, 2, 5, print), true),
        (
            Verdict::Toolable,
            Some("clippy:needless_borrow".to_string())
        )
    );
    assert_eq!(
        decide(&arms(5, 0, 4, print), true),
        (Verdict::Unclear, None)
    );
    let mut mixed = arms(5, 2, 5, print);
    if let Some(t) = mixed
        .iter_mut()
        .find(|t| t.arm == Some(Arm::Without) && !t.pass)
    {
        t.prints = vec!["cargo-test:parse::empty".to_string()];
    }
    assert_eq!(decide(&mixed, true), (Verdict::Keep, None));
    let mut cheaper = arms(5, 5, 5, &[]);
    for t in cheaper.iter_mut().filter(|t| t.arm == Some(Arm::With)) {
        t.tokens = Some(700);
    }
    assert_eq!(decide(&cheaper, true), (Verdict::Keep, None));
    for t in cheaper.iter_mut().filter(|t| t.arm == Some(Arm::With)) {
        t.tokens = Some(900);
    }
    assert_eq!(decide(&cheaper, true), (Verdict::Drop, None));
}

#[test]
fn a_finished_run_tallies_arms_and_cost() {
    let eval = parse("no-comments", GOOD).unwrap();
    let mut run = EvalRun::new("/p", &eval, &run_id("no-comments", 1), 5, 1);
    run.trial_rows = arms(5, 2, 5, &["cargo-test:x"]);
    run.finish();
    assert_eq!(run.state, RunState::Done);
    assert_eq!(run.verdict, Some(Verdict::Keep));
    assert_eq!(run.results["with"].pass, 5);
    assert_eq!(run.results["without"].pass, 2);
    assert_eq!(run.cost.tokens, 10_000);
    assert_eq!(run.cost.runner_secs, 100.0);
    let value = serde_json::to_value(&run).unwrap();
    assert_eq!(value["verdict"], "keep");
    assert_eq!(value["arms"], serde_json::json!(["with", "without"]));
    assert_eq!(value["results"]["with"]["pass"], 5);
}

#[test]
fn the_store_keeps_updates_and_stops_running_runs() {
    let dir = temp("store");
    let store = Store::new(&dir);
    let eval = parse("no-comments", GOOD).unwrap();
    let mut run = EvalRun::new("/p", &eval, "ev_1", 5, 10);
    run.state = RunState::Running;
    store.put(run).unwrap();
    store.put(EvalRun::new("/q", &eval, "ev_2", 5, 20)).unwrap();
    assert_eq!(store.runs(None).len(), 2);
    assert_eq!(store.runs(Some("/p")).len(), 1);
    store
        .update("ev_2", |r| {
            r.state = RunState::Declined;
            Ok(())
        })
        .unwrap();
    store.stop_running("restarted").unwrap();
    let kept = store.get("ev_1").unwrap();
    assert_eq!(kept.state, RunState::Failed);
    assert_eq!(kept.error.as_deref(), Some("restarted"));
    assert_eq!(store.get("ev_2").unwrap().state, RunState::Declined);
    assert!(store.update("ev_9", |_| Ok(())).is_err());
}

#[test]
fn finishing_as_stopped_keeps_measured_trials_without_a_verdict() {
    let eval = parse("no-comments", GOOD).unwrap();
    let mut run = EvalRun::new("/p", &eval, "ev_1", 5, 10);
    run.state = RunState::Running;
    run.trial_rows = vec![
        Trial {
            arm: Some(Arm::With),
            n: 0,
            pass: true,
            tokens: Some(1200),
            secs: 4.2,
            ..Trial::default()
        },
        Trial {
            arm: Some(Arm::Without),
            n: 0,
            pass: false,
            tokens: Some(900),
            secs: 3.1,
            judge_tokens: Some(150),
            ..Trial::default()
        },
    ];
    run.finish_stopped();
    assert_eq!(run.state, RunState::Stopped);
    assert_eq!(run.state.as_str(), "stopped");
    assert_eq!(run.verdict, None);
    assert_eq!(run.fingerprint, None);
    assert_eq!(run.results["with"].trials, 1);
    assert_eq!(run.results["with"].pass, 1);
    assert_eq!(run.results["without"].trials, 1);
    assert_eq!(run.cost.tokens, 2250);
    assert_eq!(run.cost.runner_secs, 7.3);
}

#[test]
fn errored_trials_make_the_verdict_unclear() {
    let mut all_errored = arms(0, 0, 5, &[]);
    for t in all_errored.iter_mut() {
        t.error = Some("quota".to_string());
    }
    assert_eq!(decide(&all_errored, true), (Verdict::Unclear, None));
    let mut one = arms(5, 0, 5, &["clippy:needless_borrow"]);
    one[1].error = Some("worktree add failed".to_string());
    assert_eq!(decide(&one, true), (Verdict::Unclear, None));
}

#[test]
fn missing_token_counts_make_the_verdict_unclear() {
    let mut silent = arms(5, 5, 5, &[]);
    for t in silent.iter_mut().filter(|t| t.arm == Some(Arm::With)) {
        t.tokens = None;
    }
    assert_eq!(decide(&silent, true), (Verdict::Unclear, None));
    let mut one = arms(5, 0, 5, &["cargo-test:x"]);
    one[0].tokens = None;
    assert_eq!(decide(&one, true), (Verdict::Unclear, None));
}

#[test]
fn fewer_than_five_trials_are_refused() {
    for n in 1..MIN_TRIALS {
        let text =
            format!(r#"{{"task":"t","subject":"a.md","grade":{{"set":"fast"}},"trials":{n}}}"#);
        assert!(parse("e", &text).is_err(), "{n}");
        assert!(!valid_trials(n as u64));
    }
    assert!(valid_trials(MIN_TRIALS as u64));
}

#[cfg(unix)]
#[test]
fn prepare_never_writes_or_deletes_through_a_symlink() {
    let dir = temp("symlink");
    let tree = dir.join("tree");
    let outside = dir.join("outside");
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::create_dir_all(outside.join("rules")).unwrap();
    std::fs::write(outside.join("rules/a.md"), "KEEP").unwrap();
    std::os::unix::fs::symlink(&outside, tree.join(".claude")).unwrap();
    assert!(prepare(&tree, Arm::With, ".claude/rules/a.md", b"NEW").is_err());
    assert_eq!(
        std::fs::read_to_string(outside.join("rules/a.md")).unwrap(),
        "KEEP"
    );
    assert!(prepare(&tree, Arm::Without, ".claude/rules/a.md", b"").is_err());
    assert!(outside.join("rules/a.md").exists());
    std::fs::create_dir_all(tree.join("docs")).unwrap();
    std::os::unix::fs::symlink(outside.join("rules/a.md"), tree.join("docs/b.md")).unwrap();
    assert!(prepare(&tree, Arm::With, "docs/b.md", b"NEW").is_err());
    assert_eq!(
        std::fs::read_to_string(outside.join("rules/a.md")).unwrap(),
        "KEEP"
    );
}

#[cfg(unix)]
#[test]
fn ancestor_rules_are_found_through_a_symlinked_trials_folder() {
    let dir = temp("linked-trials");
    std::fs::create_dir_all(dir.join("real/trials")).unwrap();
    std::fs::write(dir.join("real/CLAUDE.md"), "PARENT RULE").unwrap();
    std::os::unix::fs::symlink(dir.join("real/trials"), dir.join("link")).unwrap();
    let folder = dir.join("link/run-with-0");
    let found = ancestor_rules(&folder);
    let real = std::fs::canonicalize(dir.join("real")).unwrap();
    assert!(found.contains(&real.join("CLAUDE.md")), "{found:?}");
}

#[test]
fn ancestor_rule_files_are_found_and_fakes_are_laid() {
    let dir = temp("ancestors");
    let below = dir.join("above/trials/run-with-0");
    std::fs::create_dir_all(&below).unwrap();
    assert!(ancestor_rules(&below).is_empty());
    std::fs::write(dir.join("above/CLAUDE.md"), "PARENT RULE").unwrap();
    assert!(ancestor_rules(&below).contains(&dir.join("above/CLAUDE.md")));
    let root = dir.join("project");
    std::fs::create_dir_all(root.join("tests/fakes/bin")).unwrap();
    std::fs::write(root.join("tests/fakes/bin/tool"), "fake").unwrap();
    let tree = dir.join("tree");
    std::fs::create_dir_all(&tree).unwrap();
    lay_fakes(&root, &tree, &["tests/fakes".to_string()]).unwrap();
    assert_eq!(
        std::fs::read_to_string(tree.join("tests/fakes/bin/tool")).unwrap(),
        "fake"
    );
    assert!(lay_fakes(&root, &tree, &["tests/missing".to_string()]).is_err());
}

#[test]
fn a_new_run_carries_no_english_model_text_and_the_eval_hash_tracks_changes() {
    let eval = parse("no-comments", GOOD).unwrap();
    let run = EvalRun::new("/p", &eval, "ev_1", 5, 1);
    assert!(run.model.is_empty());
    let one = eval_hash(&eval, b"rule one");
    assert_eq!(one, eval_hash(&eval, b"rule one"));
    assert_ne!(one, eval_hash(&eval, b"rule two"));
    let mut other = eval.clone();
    other.task = "Another task.".to_string();
    assert_ne!(one, eval_hash(&other, b"rule one"));
}

#[test]
fn rules_under_an_ancestor_dot_claude_folder_count_as_leaks() {
    let home = temp("fixture-home");
    let below = home.join("work/trials/run-with-0");
    std::fs::create_dir_all(&below).unwrap();
    std::fs::create_dir_all(home.join(".claude/rules")).unwrap();
    std::fs::write(home.join(".claude/rules/house.md"), "USER RULE").unwrap();
    let found = ancestor_rules(&below);
    assert!(found.contains(&home.join(".claude/rules")), "{found:?}");
    std::fs::remove_dir_all(home.join(".claude/rules")).unwrap();
    std::fs::write(home.join(".claude/CLAUDE.md"), "USER RULE").unwrap();
    assert!(ancestor_rules(&below).contains(&home.join(".claude/CLAUDE.md")));
    std::fs::remove_file(home.join(".claude/CLAUDE.md")).unwrap();
    assert!(ancestor_rules(&below).is_empty());
}

#[test]
fn a_judge_names_another_model_family_and_its_fields_parse() {
    let eval = parse(
        "prose",
        r#"{"task":"Write the README intro.","subject":"a.md","grade":{"set":"fast"},
            "judge":{"tool":"agy","model":"gemini-4-carbon","prompt":"Plain words.","mood":1}}"#,
    )
    .unwrap();
    let judge = eval.judge.clone().unwrap();
    assert_eq!(judge.tool, "agy");
    assert_eq!(judge.model.as_deref(), Some("gemini-4-carbon"));
    assert!(eval.judged && eval.checked());
    assert_eq!(eval.unknown, vec!["judge.mood".to_string()]);
    let plain = parse("p", r#"{"task":"t","subject":"a.md","judge":{}}"#).unwrap();
    assert_eq!(plain.judge.unwrap().tool, DEFAULT_JUDGE);
    for bad in [
        r#"{"task":"t","subject":"a.md","judge":{"tool":"claude"}}"#,
        r#"{"task":"t","subject":"a.md","judge":{"model":"claude-opus-5-5"}}"#,
        r#"{"task":"t","subject":"a.md","judge":{"tool":"codex","model":"sonnet"}}"#,
        r#"{"task":"t","subject":"a.md","judge":"codex"}"#,
    ] {
        assert!(parse("p", bad).is_err(), "{bad}");
    }
    let brief = judge_brief(&eval);
    assert!(brief.contains("Write the README intro."));
    assert!(brief.contains("Plain words."));
    let args = judge_args(
        &judge,
        "gemini-4-carbon",
        "high",
        Path::new("/t"),
        Path::new("/b.md"),
        "r",
    );
    assert_eq!(args[0], "agy");
    assert!(!args.contains(&"--write".to_string()));
    assert!(!args.contains(&"--clean".to_string()));
}

#[test]
fn a_judge_score_is_read_from_its_last_score_line_and_never_decides() {
    assert_eq!(score_of("Looks fine.\nScore: 7"), Some(7.0));
    assert_eq!(score_of("**Score:** 8.5\n"), Some(8.5));
    assert_eq!(score_of("Score: 3\nmore words\nscore 6/10"), Some(6.0));
    assert_eq!(score_of("Score: 42"), None);
    assert_eq!(score_of("no number here"), None);
    let mut trials = arms(3, 3, 5, &[]);
    for t in trials.iter_mut() {
        t.score = Some(if t.arm == Some(Arm::With) { 9.0 } else { 2.0 });
    }
    assert_eq!(decide(&trials, true), (Verdict::Drop, None));
    assert_eq!(tally(&trials, Arm::With).score, Some(9.0));
    assert_eq!(tally(&trials, Arm::Without).score, Some(2.0));
    assert_eq!(decide(&trials, false), (Verdict::Unclear, None));
}
