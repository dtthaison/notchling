use super::*;

#[test]
fn personal_bot_words_map_to_their_ops() {
    assert_eq!(
        call(&["say", "assistant", "hello", "there"]),
        (
            ops::BOTS_SAY,
            json!({"bot": "assistant", "text": "hello there", "wait": true})
        )
    );
    assert_eq!(
        call(&["say", "assistant", "hi", "--no-wait", "--org", "Work"]),
        (
            ops::BOTS_SAY,
            json!({"bot": "assistant", "text": "hi", "organization": "Work"})
        )
    );
    assert!(plan_of(&["say", "assistant"]).is_err());
    assert_eq!(
        call(&["turns", "assistant"]),
        (ops::BOTS_TURNS, json!({"bot": "assistant"}))
    );
    assert_eq!(
        call(&["new-chat", "assistant"]),
        (ops::BOTS_CHAT_NEW, json!({"bot": "assistant"}))
    );
    assert_eq!(call(&["pause", "assistant"]).0, ops::BOTS_PERSONAL_PAUSE);
    assert_eq!(call(&["remove", "assistant"]).0, ops::BOTS_PERSONAL_REMOVE);
    assert_eq!(call(&["stop", "assistant"]).0, ops::BOTS_PERSONAL_STOP);
    assert_eq!(call(&["stop", "all"]).0, ops::BOTS_STOP);
    assert_eq!(call(&["personal"]).0, ops::BOTS_PERSONAL_LIST);
    assert_eq!(
        call(&["soul", "assistant", "--version", "2"]),
        (
            ops::BOTS_SOUL_GET,
            json!({"bot": "assistant", "version": 2})
        )
    );
    assert_eq!(
        call(&["soul", "history", "assistant"]).0,
        ops::BOTS_SOUL_HISTORY
    );
    assert_eq!(call(&["memory", "assistant"]).0, ops::BOTS_MEMORY_GET);
    assert_eq!(
        call(&["skill", "add", "assistant", "--from", "builtin:brief"]),
        (
            ops::BOTS_SKILL_REQUEST,
            json!({"bot": "assistant", "from": "builtin:brief"})
        )
    );
    assert_eq!(
        call(&["skill", "off", "assistant", "brief"]),
        (
            ops::BOTS_SKILL_OFF,
            json!({"bot": "assistant", "name": "brief"})
        )
    );
    assert_eq!(
        call(&["skill", "remove", "assistant", "brief"]),
        (
            ops::BOTS_SKILL_REMOVE,
            json!({"bot": "assistant", "name": "brief"})
        )
    );
    assert_eq!(
        call(&["skill", "show", "assistant", "brief"]),
        (
            ops::BOTS_SKILL_GET,
            json!({"bot": "assistant", "name": "brief"})
        )
    );
    assert_eq!(call(&["skills", "assistant"]).0, ops::BOTS_SKILLS);
    assert_eq!(
        call(&["soul", "revert", "assistant", "--to", "2"]),
        (
            ops::BOTS_SOUL_REVERT_REQUEST,
            json!({"bot": "assistant", "to": 2})
        )
    );
    assert_eq!(
        call(&["personal", "install"]).0,
        ops::BOTS_PERSONAL_INSTALL_REQUEST
    );
    let file = std::env::temp_dir().join(format!("nl-soul-cli-{}.md", std::process::id()));
    std::fs::write(&file, "---\nname: Mai\n---\nHi").expect("write");
    let path = file.to_string_lossy().into_owned();
    let (op, args) = call(&["soul", "propose", "assistant", "--file", &path]);
    let _ = std::fs::remove_file(&file);
    assert_eq!(op, ops::BOTS_SOUL_PROPOSE);
    assert_eq!(args["text"], "---\nname: Mai\n---\nHi");
    let (_, rel) = call(&["skill", "add", "assistant", "--from", "mine/plan"]);
    assert!(rel["from"].as_str().is_some_and(|p| {
        std::path::Path::new(p).is_absolute() && std::path::Path::new(p).ends_with("mine/plan")
    }));
    assert_eq!(
        call(&["journal", "assistant", "--day", "2026-12-09", "--run", "t1"]),
        (
            ops::BOTS_JOURNAL,
            json!({"bot": "assistant", "day": "2026-12-09", "run": "t1"})
        )
    );
    assert_eq!(
        call(&[
            "memory",
            "propose",
            "assistant",
            "likes",
            "tea",
            "--core",
            "user"
        ]),
        (
            ops::BOTS_MEMORY_PROPOSE,
            json!({"bot": "assistant", "text": "likes tea", "core": "user"})
        )
    );
}

fn plan_of(args: &[&str]) -> Result<Plan, String> {
    let raw: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    plan(&scan_with_flags(&raw, USAGE, &own(), FLAGS).unwrap())
}

fn call(args: &[&str]) -> (&'static str, Value) {
    match plan_of(args).unwrap() {
        Plan::Call(op, args) => (op, args),
        Plan::Card(op, _) => panic!("{op} is a card"),
    }
}

#[test]
fn reads_map_to_their_ops() {
    assert_eq!(call(&["list"]), (ops::BOTS_LIST, json!({})));
    assert_eq!(
        call(&["list", "--project", "a/b"]),
        (ops::BOTS_LIST, json!({"project": "a/b"}))
    );
    assert_eq!(
        call(&["show", "reviewer", "--project", "p"]),
        (ops::BOTS_GET, json!({"bot": "reviewer", "project": "p"}))
    );
    assert_eq!(
        call(&["triggers", "builder", "--project", "p"]).0,
        ops::BOTS_TRIGGERS
    );
    assert_eq!(
        call(&["runs", "scout", "--limit", "5"]),
        (ops::BOTS_RUNS, json!({"bot": "scout", "limit": 5}))
    );
    assert_eq!(call(&["templates"]).0, ops::BOTS_TEMPLATES);
    assert_eq!(
        call(&["reviews", "p", "--limit", "3"]),
        (ops::BOTS_REVIEWS, json!({"project": "p", "limit": 3}))
    );
    assert_eq!(
        call(&["reviews", "p"]),
        (ops::BOTS_REVIEWS, json!({"project": "p"}))
    );
    assert!(plan_of(&["reviews"]).is_err());
}

#[test]
fn a_read_that_needs_a_project_says_so() {
    let e = plan_of(&["show", "reviewer"]).err().unwrap();
    assert!(e.contains("--project"), "{e}");
    let e = plan_of(&["runs", "--limit", "many"]).err().unwrap();
    assert!(e.contains("--limit takes a number"), "{e}");
}

#[test]
fn verify_and_verdicts_map_to_their_ops() {
    assert_eq!(
        call(&["verify", "12"]),
        (ops::BOTS_VERIFY, json!({"number": 12}))
    );
    assert_eq!(
        call(&["verify", "12", "--project", "p"]),
        (ops::BOTS_VERIFY, json!({"number": 12, "project": "p"}))
    );
    assert!(plan_of(&["verify"]).is_err());
    assert!(plan_of(&["verify", "0"]).is_err());
    assert!(plan_of(&["verify", "x"]).is_err());
    assert_eq!(call(&["verdicts"]), (ops::BOTS_VERDICTS, json!({})));
    assert_eq!(
        call(&["verdicts", "--project", "p", "--limit", "4"]),
        (ops::BOTS_VERDICTS, json!({"project": "p", "limit": 4}))
    );
    let e = plan_of(&["verdicts", "--limit", "many"]).err().unwrap();
    assert!(e.contains("--limit takes a number"), "{e}");
}

#[test]
fn stop_takes_a_project_or_all() {
    assert_eq!(
        call(&["stop", "all"]),
        (ops::BOTS_STOP, json!({"all": true}))
    );
    assert_eq!(
        call(&["stop", "--project", "p"]),
        (ops::BOTS_STOP, json!({"project": "p"}))
    );
    assert!(plan_of(&["stop"]).is_err());
}

#[test]
fn propose_and_install_open_one_card_with_the_consent_options() {
    for word in ["propose", "install"] {
        let Plan::Card(op, body) = plan_of(&[
            word,
            "maintainer",
            "--project",
            "p",
            "--only",
            "planner, builder",
            "--schedule",
            "0 9 * * *",
            "--purpose",
            "keep it tidy",
            "--reason",
            "weekly",
            "--key",
            "k",
            "--dry-run",
        ])
        .unwrap() else {
            panic!("not a card")
        };
        assert_eq!(op, ops::BOTS_PROPOSE);
        assert_eq!(body["template"], "maintainer");
        assert_eq!(body["only"], json!(["planner", "builder"]));
        assert_eq!(body["schedule"], json!({"expr": "0 9 * * *", "tz": "UTC"}));
        assert_eq!(body["purpose"], "keep it tidy");
        assert_eq!(body["consent"]["reason"], "weekly");
        assert_eq!(body["consent"]["key"], "k");
        assert_eq!(body["dryRun"], true);
    }
    assert!(plan_of(&["propose", "maintainer"]).is_err());
}

fn card(words: &[&str]) -> (String, Value) {
    let Plan::Card(op, mut body) = plan_of(words).unwrap() else {
        panic!("not a card")
    };
    assert!(body["consent"].is_object(), "{body}");
    if let Some(map) = body.as_object_mut() {
        map.remove("consent");
    }
    (op.to_string(), body)
}

#[test]
fn trigger_level_and_live_probe_go_through_a_card_with_a_reason() {
    let Plan::Card(op, body) =
        plan_of(&["level", "active", "--project", "p", "--reason", "ship it"]).unwrap()
    else {
        panic!("not a card")
    };
    assert_eq!(op, ops::BOTS_LEVEL_SET);
    assert_eq!(body["consent"]["reason"], "ship it");
    assert_eq!(
        card(&["trigger", "on", "t-1"]),
        (
            ops::BOTS_TRIGGER_UPDATE.to_string(),
            json!({"id": "t-1", "on": true})
        )
    );
    assert_eq!(
        card(&["trigger", "off", "t-1"]),
        (
            ops::BOTS_TRIGGER_UPDATE.to_string(),
            json!({"id": "t-1", "on": false})
        )
    );
}

#[test]
fn trigger_add_takes_exactly_one_kind() {
    assert_eq!(
        card(&[
            "trigger",
            "add",
            "reviewer",
            "--project",
            "p",
            "--recipe",
            "review",
            "--cron",
            "*/5 * * * *",
            "--tz",
            "Asia/Ho_Chi_Minh",
            "--share",
            "20"
        ]),
        (
            ops::BOTS_TRIGGER_ADD.to_string(),
            json!({"bot": "reviewer", "project": "p", "recipe": "review", "kind": "cron",
                "expr": "*/5 * * * *", "tz": "Asia/Ho_Chi_Minh", "share": 20})
        )
    );
    assert_eq!(
        card(&[
            "trigger",
            "add",
            "scout",
            "manual",
            "--project",
            "p",
            "--recipe",
            "scout"
        ])
        .1["kind"],
        "manual"
    );
    assert_eq!(
        card(&[
            "trigger",
            "add",
            "scout",
            "--project",
            "p",
            "--recipe",
            "scout",
            "--event",
            "push"
        ])
        .1["event"],
        "push"
    );
    assert_eq!(
        card(&[
            "trigger",
            "add",
            "scout",
            "--project",
            "p",
            "--recipe",
            "scout",
            "--at",
            "5"
        ])
        .1["at"],
        5
    );
    assert!(plan_of(&[
        "trigger",
        "add",
        "scout",
        "--project",
        "p",
        "--recipe",
        "scout"
    ])
    .is_err());
    assert!(plan_of(&[
        "trigger",
        "add",
        "scout",
        "--project",
        "p",
        "--recipe",
        "scout",
        "--cron",
        "* * * * *",
        "--at",
        "5"
    ])
    .is_err());
    assert!(plan_of(&[
        "trigger",
        "add",
        "scout",
        "--project",
        "p",
        "--cron",
        "* * * * *"
    ])
    .is_err());
    assert_eq!(
        card(&["trigger", "remove", "t-1"]),
        (ops::BOTS_TRIGGER_REMOVE.to_string(), json!({"id": "t-1"}))
    );
}

#[test]
fn level_names_the_project_and_optionally_the_bot() {
    assert_eq!(
        card(&["level", "watch", "--project", "p", "--bot", "builder"]),
        (
            ops::BOTS_LEVEL_SET.to_string(),
            json!({"level": "watch", "project": "p", "bot": "builder"})
        )
    );
}

#[test]
fn an_unknown_word_gives_the_usage() {
    assert_eq!(plan_of(&["frobnicate"]).err().unwrap(), USAGE);
    assert_eq!(plan_of(&[]).err().unwrap(), USAGE);
}

#[test]
fn the_usage_names_every_subcommand() {
    for word in [
        "list",
        "show",
        "triggers",
        "runs",
        "templates",
        "stop",
        "propose",
        "install",
        "trigger add",
        "trigger remove",
        "level",
    ] {
        assert!(USAGE.contains(&format!("notchling bot {word}")), "{word}");
    }
}

#[test]
fn the_command_parses_to_the_bot_command() {
    assert_eq!(
        crate::cli::parse(["bot".to_string(), "list".to_string()]),
        Ok(crate::cli::Command::Run {
            name: "bot",
            args: vec!["list".to_string()]
        })
    );
}

#[test]
fn phase_three_bot_commands_route_to_the_reserved_ops() {
    for (words, op) in [
        (&["publishes", "--item", "w"][..], ops::BOTS_PUBLISHES),
        (&["pr", "ready", "12", "--project", "p"], ops::BOTS_PR_READY),
        (
            &["probe", "publish", "--issue", "1", "--live"],
            ops::BOTS_PUBLISH_PROBE,
        ),
        (&["checks", "w"], ops::BOTS_CHECKS),
        (&["marks"], ops::BOTS_MARKS),
        (&["where", "--item", "w"], ops::BOTS_PLACEMENT),
        (
            &["probe", "checks", "--node", "worker"],
            ops::BOTS_CHECKS_PROBE,
        ),
        (
            &["cost", "--merged", "--since", "2026-11-30"],
            ops::BOTS_COST,
        ),
        (&["replays", "r"], ops::BOTS_REPLAYS),
    ] {
        if op == ops::BOTS_PUBLISH_PROBE {
            assert_eq!(card(words).0, op);
        } else {
            assert_eq!(call(words).0, op);
        }
    }
    assert_eq!(
        card(&["probe", "publish", "--issue", "1", "--live"]).1,
        json!({"issue": 1, "live": true})
    );

    for (words, op, field, value) in [
        (
            &["mark", "worker", "checks", "on", "--at-once", "2"][..],
            ops::BOTS_MARK_SET,
            "atOnce",
            json!(2),
        ),
        (
            &[
                "grant",
                "builder",
                "--project",
                "p",
                "--publish",
                "push,draft_pr",
                "--no-checks",
            ],
            ops::BOTS_GRANT_REQUEST,
            "powers",
            json!({"checks": false, "publish": ["push", "draft_pr"]}),
        ),
        (
            &["shortcut", "--project", "p", "on"],
            ops::PROJECTS_SET,
            "planShortcut",
            json!(true),
        ),
        (
            &["replay", "set", "--item", "w"],
            ops::BOTS_REPLAY,
            "items",
            json!(["w"]),
        ),
    ] {
        let args: Vec<_> = words
            .iter()
            .copied()
            .chain(["--wait", "--dry-run", "--json"])
            .collect();
        let Plan::Card(found, body) = plan_of(&args).expect("plan") else {
            panic!("expected card for {op}");
        };
        assert_eq!(found, op);
        assert_eq!(body[field], value);
        assert_eq!(body["dryRun"], true);
        assert!(body["consent"].is_object());
    }
}

#[test]
fn a_share_may_be_kept_to_the_users_own_chats() {
    assert_eq!(
        call(&[
            "secret",
            "share",
            "assistant",
            "notion-assistant",
            "--connector",
            "notion",
            "--owner-only"
        ]),
        (
            ops::BOTS_SECRET_SHARE_REQUEST,
            json!({"bot": "assistant", "entry": "notion-assistant", "connector": "notion",
                "ownerTurnsOnly": true})
        )
    );
}

#[test]
fn eval_and_page_publish_map_to_their_ops() {
    assert_eq!(call(&["eval"]), (ops::BOTS_EVAL_RUN, json!({})));
    assert_eq!(
        call(&["eval", "assistant", "--skill", "morning-brief"]),
        (
            ops::BOTS_EVAL_RUN,
            json!({"bot": "assistant", "skill": "morning-brief"})
        )
    );
    assert_eq!(
        call(&["eval", "--live"]),
        (ops::BOTS_EVAL_RUN, json!({"live": true}))
    );
    let (op, args) = call(&["page", "publish", "assistant", "p1", "--to", "/tmp/out"]);
    assert_eq!(op, ops::BOTS_PAGE_PUBLISH_REQUEST);
    assert_eq!(args["bot"], "assistant");
    assert_eq!(args["id"], "p1");
    assert_eq!(args["to"], "/tmp/out");
    let (_, args) = call(&["page", "publish", "assistant", "p1"]);
    assert!(args.get("to").is_none());
    for word in ["eval", "page publish"] {
        assert!(USAGE.contains(&format!("notchling bot {word}")), "{word}");
    }
}

#[test]
fn a_free_change_or_a_dry_run_never_says_the_user_said_yes() {
    let free = super::done_line(&serde_json::json!({"free": true, "state": "applied"}));
    assert_eq!(free, "Done.");
    let dry = super::done_line(&serde_json::json!({"dryRun": true, "free": true}));
    assert_eq!(dry, "Dry run: nothing changed.");
}
