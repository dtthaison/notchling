use super::*;

fn scanned(args: &[&str], usage: &str) -> Result<Scanned, String> {
    let raw: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    scan(&raw, usage, &OWN)
}

fn call(
    args: &[&str],
    plan: fn(&Scanned) -> Result<Plan, String>,
    usage: &str,
) -> Result<(&'static str, Value), String> {
    match plan(&scanned(args, usage)?)? {
        Plan::Call(op, args) => Ok((op, args)),
        Plan::Card(op, _) => panic!("{op} is a card"),
    }
}

#[test]
fn the_list_carries_its_filters() {
    assert_eq!(
        call(&[], list_plan, USAGE).unwrap(),
        (ops::OUTPUTS_LIST, json!({}))
    );
    assert_eq!(
        call(
            &[
                "--project",
                "p",
                "--bot",
                "planner",
                "--kind",
                "spec, report",
                "--pinned",
                "true",
                "--limit",
                "5",
                "--before",
                "o-9"
            ],
            list_plan,
            USAGE
        )
        .unwrap(),
        (
            ops::OUTPUTS_LIST,
            json!({"project": "p", "bot": "planner", "kinds": ["spec", "report"],
                "pinned": true, "limit": 5, "before": "o-9"})
        )
    );
    assert!(call(&["--pinned", "maybe"], list_plan, USAGE)
        .unwrap_err()
        .contains("true or false"));
    assert!(call(&["--limit", "x"], list_plan, USAGE)
        .unwrap_err()
        .contains("number"));
    assert_eq!(call(&["extra"], list_plan, USAGE).unwrap_err(), USAGE);
}

#[test]
fn one_output_reads_pins_and_saves_to_an_absolute_path() {
    assert_eq!(
        call(&["o-3"], plan, USAGE).unwrap(),
        (ops::OUTPUTS_GET, json!({"id": "o-3"}))
    );
    let dir = std::env::temp_dir();
    let save_path = dir.join("out.md").to_string_lossy().into_owned();
    assert_eq!(
        call(
            &["o-3", "--save", &save_path, "--max-bytes", "100"],
            plan,
            USAGE
        )
        .unwrap(),
        (
            ops::OUTPUTS_GET,
            json!({"id": "o-3", "save": save_path, "maxBytes": 100})
        )
    );
    let (_, relative) = call(&["o-3", "--save", "out.md"], plan, USAGE).unwrap();
    let saved = relative["save"].as_str().unwrap();
    assert!(std::path::Path::new(saved).is_absolute());
    assert!(saved.ends_with("out.md"));
    assert_eq!(
        call(&["pin", "o-3"], plan, USAGE).unwrap(),
        (ops::OUTPUTS_PIN, json!({"id": "o-3"}))
    );
    assert_eq!(call(&[], plan, USAGE).unwrap_err(), USAGE);
}

#[test]
fn remove_is_a_card_with_the_consent_flags() {
    let s = scanned(
        &[
            "remove",
            "o-3",
            "--reason",
            "stale",
            "--key",
            "k1",
            "--dry-run",
        ],
        USAGE,
    )
    .unwrap();
    match plan(&s).unwrap() {
        Plan::Card(op, body) => {
            assert_eq!(op, ops::OUTPUTS_REMOVE);
            assert_eq!(body["id"], "o-3");
            assert_eq!(body["consent"]["reason"], "stale");
            assert_eq!(body["consent"]["key"], "k1");
            assert_eq!(body["dryRun"], true);
        }
        Plan::Call(op, _) => panic!("{op} is a call"),
    }
}

#[test]
fn the_work_commands_map_to_their_ops() {
    assert_eq!(
        call(
            &["outputs", "w-1", "--kind", "spec", "--run", "r1", "--limit", "3"],
            work_plan,
            WORK_USAGE
        )
        .unwrap(),
        (
            ops::WORK_OUTPUTS,
            json!({"id": "w-1", "kinds": ["spec"], "run": "r1", "limit": 3})
        )
    );
    let dir = std::env::temp_dir().join("work");
    let spec_file_path = dir.join("spec.json").to_string_lossy().into_owned();
    let (op, args) = call(
        &["output", "add", "w-1", &spec_file_path, "--kind", "spec"],
        work_plan,
        WORK_USAGE,
    )
    .unwrap();
    assert_eq!(op, ops::WORK_OUTPUT_ADD);
    assert_eq!(
        args,
        json!({"id": "w-1", "path": spec_file_path, "kind": "spec"})
    );
    assert!(call(&["output", "add", "w-1", "/x"], work_plan, WORK_USAGE)
        .unwrap_err()
        .contains("--kind"));
    assert_eq!(
        call(&["nothing"], work_plan, WORK_USAGE).unwrap_err(),
        WORK_USAGE
    );
}

#[test]
fn the_commands_parse_to_their_variants() {
    assert_eq!(
        crate::cli::parse(["outputs".to_string()]),
        Ok(crate::cli::Command::Run {
            name: "outputs",
            args: vec![]
        })
    );
    assert_eq!(
        crate::cli::parse(["output".to_string(), "o-1".to_string()]),
        Ok(crate::cli::Command::Run {
            name: "output",
            args: vec!["o-1".to_string()]
        })
    );
}

#[test]
fn the_removed_line_names_the_output() {
    let reply = json!({"request": {"change": {"id": "o-4"}}});
    assert_eq!(
        removed_line(&reply),
        "Done: removed o-4 (the user said yes)."
    );
    assert_eq!(
        removed_line(&json!({})),
        "Done: removed the output (the user said yes)."
    );
}
