use super::*;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn parse_in(list: &[&str]) -> Result<Parsed, ParseError> {
    parse(
        &args(list),
        Path::new("/tmp/w"),
        Some(Path::new("/home/me")),
    )
}

#[cfg(unix)]
#[test]
fn flags_and_prompt() {
    let p = parse_in(&[
        "agy",
        "--model",
        "gemini-4-argon",
        "--effort",
        "HIGH",
        "--folder",
        "src",
        "--out",
        "~/x",
        "--write",
        "--timeout",
        "60",
        "--json",
        "--",
        "review",
        "--this",
    ])
    .unwrap();
    let o = p.options;
    assert_eq!(o.tool, Tool::Agy);
    assert_eq!(o.model.as_deref(), Some("gemini-4-argon"));
    assert_eq!(o.effort.as_deref(), Some("high"));
    assert_eq!(o.folder, "/tmp/w/src");
    assert_eq!(o.out.as_deref(), Some("/home/me/x"));
    assert!(o.write && p.json);
    assert_eq!(o.timeout, Duration::from_secs(60));
    assert_eq!(
        o.prompt, "review --this",
        "everything after -- is the prompt, flags included"
    );
}

#[cfg(unix)]
#[test]
fn defaults_are_read_only_in_the_current_folder_for_half_an_hour() {
    let p = parse_in(&["codex", "hello", "world"]).unwrap();
    assert_eq!(p.options.folder, "/tmp/w");
    assert!(!p.options.write && !p.json);
    assert_eq!(p.options.timeout, Duration::from_secs(1800));
    assert_eq!(p.options.prompt, "hello world");
    assert_eq!(p.options.session, None);
}

#[test]
fn errors() {
    assert!(parse_in(&["gemini", "--", "x"]).is_err());
    assert!(parse_in(&[]).is_err());
    assert!(parse_in(&["codex"]).is_err(), "no prompt");
    assert!(parse_in(&["codex", "--", "  "]).is_err(), "blank prompt");
    assert!(
        parse_in(&["codex", "--model", "--", "x"]).is_err(),
        "flag without value"
    );
    assert!(parse_in(&["codex", "--model"]).is_err());
    assert!(parse_in(&["codex", "--nope", "x"]).is_err());
    for bad in ["0", "-3", "abc", "inf", "NaN"] {
        let e = parse_in(&["codex", "--timeout", bad, "x"]);
        assert_eq!(
            e.unwrap_err().message,
            "--timeout takes seconds.",
            "{bad:?}"
        );
    }
    assert_eq!(
        parse_in(&["Antigravity", "make", "it"])
            .unwrap()
            .options
            .tool,
        Tool::Agy
    );
    let none = parse_in(&["nope"]).unwrap_err().message;
    assert!(none.starts_with("Name the tool first: codex, agy or claude.\nUsage:"));
}

#[test]
fn a_huge_timeout_is_capped_and_a_fraction_is_kept() {
    let o = parse_in(&["codex", "--timeout", "1e30", "x"])
        .unwrap()
        .options;
    assert_eq!(o.timeout, Duration::from_secs(315_360_000));
    let o = parse_in(&["codex", "--timeout", "0.25", "x"])
        .unwrap()
        .options;
    assert_eq!(o.timeout, Duration::from_millis(250));
}

#[test]
fn the_prompt_can_come_from_a_file() {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-delegate-opts-{}", std::process::id())),
    );
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("p.txt"), "from file\n").unwrap();
    let p = parse(&args(&["agy", "--prompt-file", "p.txt"]), &dir, None).unwrap();
    assert_eq!(p.options.prompt, "from file");
    let missing = parse(&args(&["agy", "--prompt-file", "nope.txt"]), &dir, None);
    assert_eq!(missing.unwrap_err().message, "Couldn't read nope.txt.");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn paths_are_tidied_without_touching_the_disk() {
    let cwd = Path::new("/a/b");
    let home = Some(Path::new("/h"));
    assert_eq!(absolute("", cwd, home), "/a/b");
    assert_eq!(absolute("../c/./d", cwd, home), "/a/c/d");
    assert_eq!(absolute("~", cwd, home), "/h");
    assert_eq!(absolute("~/x/../y", cwd, home), "/h/y");
    assert_eq!(absolute("/etc//x/", cwd, home), "/etc/x");
    assert_eq!(
        absolute("~/x", cwd, None),
        "/a/b/~/x",
        "no home known: ~ is just a name"
    );
}

#[test]
fn nesting_stops_at_two() {
    assert_eq!(enter_depth(None), Ok(1));
    assert_eq!(enter_depth(Some("")), Ok(1));
    assert_eq!(enter_depth(Some("junk")), Ok(1));
    assert_eq!(enter_depth(Some("1")), Ok(2));
    let refused = enter_depth(Some("2")).unwrap_err();
    assert_eq!(
        refused,
        "This job was itself delegated 2 times; do it yourself instead of delegating again."
    );
    assert!(enter_depth(Some("9")).is_err());
}

#[test]
fn tool_names() {
    assert_eq!(Tool::Codex.raw(), "codex");
    assert_eq!(Tool::Agy.title(), "Antigravity CLI");
    assert_eq!(Tool::from_name("CODEX"), Some(Tool::Codex));
}

#[test]
fn machine_is_taken_out_before_the_double_dash_only() {
    let (machine, rest) = take_machine(&args(&[
        "agy",
        "--machine",
        "w1",
        "--json",
        "--",
        "--machine",
        "x",
    ]))
    .unwrap();
    assert_eq!(machine.as_deref(), Some("w1"));
    assert_eq!(rest, args(&["agy", "--json", "--", "--machine", "x"]));
    let (none, same) = take_machine(&args(&["codex", "--", "hi"])).unwrap();
    assert_eq!(none, None);
    assert_eq!(same, args(&["codex", "--", "hi"]));
    let (first, rest) = take_machine(&args(&["--machine", "w1", "agy", "--", "hi"])).unwrap();
    assert_eq!(first.as_deref(), Some("w1"));
    assert_eq!(rest, args(&["agy", "--", "hi"]));
}

#[test]
fn machine_needs_one_node_name() {
    for list in [
        &["agy", "--machine"][..],
        &["agy", "--machine", "--json"][..],
        &["agy", "--machine", "a", "--machine", "b", "--", "x"][..],
    ] {
        assert!(take_machine(&args(list)).is_err(), "{list:?}");
    }
}

#[test]
fn to_args_round_trips_through_parse() {
    let first = parse_in(&[
        "agy",
        "--model",
        "m",
        "--effort",
        "low",
        "--folder",
        "src",
        "--out",
        "o",
        "--session",
        "s1",
        "--timeout",
        "90.5",
        "--json",
        "--",
        "--odd",
        "prompt",
    ])
    .unwrap();
    let list = to_args(&first);
    let words: Vec<&str> = list.iter().map(String::as_str).collect();
    assert_eq!(first, parse_in(&words).unwrap());
    let plain = to_args(&parse_in(&["codex", "--", "hi"]).unwrap());
    assert_eq!(plain.first().map(String::as_str), Some("codex"));
    assert!(!plain.iter().any(|a| a == "--json" || a == "--write"));
    assert_eq!(plain.last().map(String::as_str), Some("hi"));
}

#[test]
fn a_remote_timeout_has_a_ceiling_above_the_default() {
    assert_eq!(MAX_REMOTE_TIMEOUT_SECS, 2_100);
    assert!(std::hint::black_box(MAX_REMOTE_TIMEOUT_SECS) > DEFAULT_TIMEOUT_SECS);
}

#[test]
fn claude_takes_an_account_and_only_claude_does() {
    let p = parse_in(&[
        "claude",
        "--account",
        "me@example.com",
        "--model",
        "opus",
        "x",
    ])
    .unwrap();
    assert_eq!(p.options.tool, Tool::Claude);
    assert_eq!(p.account.as_deref(), Some("me@example.com"));
    let none = parse_in(&["claude", "x"]).unwrap();
    assert_eq!(none.account, None);
    let err = parse_in(&["codex", "--account", "a", "x"]).unwrap_err();
    assert_eq!(
        err.message,
        "--account only goes with delegate claude or agy."
    );
    assert!(parse_in(&["claude", "--account"]).is_err());
}

#[test]
fn agy_takes_an_account_with_or_without_write() {
    let p = parse_in(&["agy", "--account", "auto", "x"]).unwrap();
    assert_eq!(p.options.tool, Tool::Agy);
    assert_eq!(p.account.as_deref(), Some("auto"));
    let p = parse_in(&["agy", "--write", "--account", "b@example.com", "x"]).unwrap();
    assert!(p.options.write);
    assert_eq!(p.account.as_deref(), Some("b@example.com"));
}

#[test]
fn the_account_survives_to_args() {
    let p = parse_in(&["claude", "--account", "auto", "--write", "--", "go"]).unwrap();
    let list = to_args(&p);
    assert_eq!(list[0], "claude");
    let at = list.iter().position(|a| a == "--account").unwrap();
    assert_eq!(list[at + 1], "auto");
    assert_eq!(
        parse_in(&list.iter().map(String::as_str).collect::<Vec<_>>()).unwrap(),
        p
    );
}

#[test]
fn commands_are_a_trimmed_list_that_needs_claude_and_write() {
    let p = parse_in(&[
        "claude",
        "--write",
        "--commands",
        " cargo , rg,,git status ,",
        "--",
        "go",
    ])
    .unwrap();
    assert_eq!(p.options.commands, args(&["cargo", "rg", "git status"]));
    assert!(parse_in(&["claude", "--write", "x"])
        .unwrap()
        .options
        .commands
        .is_empty());
    let err = parse_in(&["codex", "--write", "--commands", "cargo", "x"]).unwrap_err();
    assert_eq!(
        err.message,
        "--commands only goes with delegate claude or agy."
    );
    let agy = parse_in(&["agy", "--write", "--commands", "cargo test", "x"]).unwrap();
    assert_eq!(agy.options.commands, args(&["cargo test"]));
    assert!(agy.commands_given);
    let err = parse_in(&["claude", "--commands", "cargo", "x"]).unwrap_err();
    assert_eq!(err.message, "--commands needs --write.");
    assert!(parse_in(&["claude", "--write", "--commands"]).is_err());
    assert!(parse_in(&["claude", "--write", "--commands", " , ", "x"]).is_err());
}

#[test]
fn commands_with_a_newline_a_backtick_or_a_substitution_or_too_many_or_too_long_are_refused() {
    for bad in [
        "a\nb",
        "a`b`",
        "echo $(id)",
        "ok,a\rb",
        "*",
        "cargo*",
        "ls) Edit(*",
        ":",
        "git:status",
        "echo $HOME",
        " --foo",
        "-rf",
        "a\0b",
    ] {
        assert!(
            parse_in(&["claude", "--write", "--commands", bad, "x"]).is_err(),
            "{bad:?}"
        );
    }
    let long = "a".repeat(MAX_COMMAND_CHARS + 1);
    assert!(parse_in(&["claude", "--write", "--commands", &long, "x"]).is_err());
    let fits = "a".repeat(MAX_COMMAND_CHARS);
    assert!(parse_in(&["claude", "--write", "--commands", &fits, "x"]).is_ok());
    let many = (0..=MAX_COMMANDS)
        .map(|n| format!("c{n}"))
        .collect::<Vec<_>>()
        .join(",");
    assert!(parse_in(&["claude", "--write", "--commands", &many, "x"]).is_err());
    let most = (0..MAX_COMMANDS)
        .map(|n| format!("c{n}"))
        .collect::<Vec<_>>()
        .join(",");
    assert!(parse_in(&["claude", "--write", "--commands", &most, "x"]).is_ok());
}

#[test]
fn commands_survive_to_args() {
    let p = parse_in(&[
        "claude",
        "--write",
        "--commands",
        "cargo,git status",
        "--",
        "go",
    ])
    .unwrap();
    let list = to_args(&p);
    let at = list.iter().position(|a| a == "--commands").unwrap();
    assert_eq!(list[at + 1], "cargo,git status");
    assert_eq!(
        parse_in(&list.iter().map(String::as_str).collect::<Vec<_>>()).unwrap(),
        p
    );
    assert!(!to_args(&parse_in(&["claude", "go"]).unwrap())
        .iter()
        .any(|a| a == "--commands"));
}

#[test]
fn commands_none_gives_an_empty_list_that_was_given_and_survives_to_args() {
    let p = parse_in(&["claude", "--write", "--commands", "none", "--", "go"]).unwrap();
    assert!(p.options.commands.is_empty());
    assert!(p.commands_given);
    let list = to_args(&p);
    let at = list.iter().position(|a| a == "--commands").unwrap();
    assert_eq!(list[at + 1], NO_COMMANDS);
    assert_eq!(
        parse_in(&list.iter().map(String::as_str).collect::<Vec<_>>()).unwrap(),
        p
    );
    let unset = parse_in(&["claude", "--write", "go"]).unwrap();
    assert!(!unset.commands_given);
    assert!(parse_in(&["claude", "--commands", "none", "go"]).is_ok());
}

#[test]
fn command_ok_matches_the_commands_rules() {
    assert!(command_ok("cargo test"));
    assert!(command_ok("env PYTHONPATH=tools/guard python3 -m guard"));
    for bad in ["", "-rf", "a:b", "echo $HOME", "a*", "(x)", "a`b`", "a\nb"] {
        assert!(!command_ok(bad), "{bad:?}");
    }
    assert!(!command_ok(&"a".repeat(MAX_COMMAND_CHARS + 1)));
}

#[test]
fn map_is_a_flag_that_is_off_by_default_and_survives_to_args() {
    assert!(!parse_in(&["codex", "go"]).unwrap().options.map);
    let p = parse_in(&["agy", "--map", "--write", "--json", "--", "go"]).unwrap();
    assert!(p.options.map);
    let list = to_args(&p);
    let map_at = list.iter().position(|a| a == "--map").unwrap();
    let json_at = list.iter().position(|a| a == "--json").unwrap();
    assert!(map_at < json_at);
    assert_eq!(
        parse_in(&list.iter().map(String::as_str).collect::<Vec<_>>()).unwrap(),
        p
    );
    assert!(!to_args(&parse_in(&["agy", "go"]).unwrap())
        .iter()
        .any(|a| a == "--map"));
    assert!(USAGE.contains("[--write] [--map]"));
}

#[test]
fn a_claude_timeout_longer_than_the_daemon_keeps_a_job_is_refused() {
    let most = MAX_CLAUDE_TIMEOUT_SECS.to_string();
    let over = (MAX_CLAUDE_TIMEOUT_SECS + 1).to_string();
    assert!(parse_in(&["claude", "--timeout", &most, "--", "go"]).is_ok());
    let err = parse_in(&["claude", "--timeout", &over, "--", "go"]).unwrap_err();
    assert!(err.message.contains("at most"), "{}", err.message);
    assert!(parse_in(&["codex", "--timeout", &over, "--", "go"]).is_ok());
}

#[test]
fn a_reason_is_kept_and_cut_to_its_limit() {
    let p = parse_in(&["agy", "--reason", "Gemini 5h 0% -> a@b.c", "--", "go"]).unwrap();
    assert_eq!(p.reason.as_deref(), Some("Gemini 5h 0% -> a@b.c"));
    let long = "x".repeat(MAX_REASON_CHARS + 50);
    let p = parse_in(&["codex", "--reason", &long, "--", "go"]).unwrap();
    assert_eq!(p.reason.unwrap().chars().count(), MAX_REASON_CHARS);
    assert_eq!(parse_in(&["codex", "--", "go"]).unwrap().reason, None);
}

#[test]
fn the_disk_wait_defaults_to_ten_minutes_and_is_not_the_timeout() {
    let p = parse_in(&["codex", "--write", "--timeout", "90", "--", "go"]).unwrap();
    assert_eq!(p.disk_wait, Duration::from_secs(600));
    assert!(!to_args(&p).iter().any(|a| a == "--disk-wait"));
    assert!(p.role.is_none() && !to_args(&p).iter().any(|a| a == "--for"));
}

#[test]
fn a_disk_wait_flag_and_no_wait_set_the_limit_and_travel_with_the_job() {
    let p = parse_in(&["codex", "--disk-wait", "45", "--", "go"]).unwrap();
    assert_eq!(p.disk_wait, Duration::from_secs(45));
    let again = parse_in(&to_args(&p).iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
    assert_eq!(again.disk_wait, Duration::from_secs(45));
    let none = parse_in(&["codex", "--no-wait", "--", "go"]).unwrap();
    assert_eq!(none.disk_wait, Duration::ZERO);
    let zero = parse_in(&["codex", "--disk-wait", "0", "--", "go"]).unwrap();
    assert_eq!(zero.disk_wait, Duration::ZERO);
    let err = parse_in(&["codex", "--disk-wait", "soon", "--", "go"]).unwrap_err();
    assert!(err.message.contains("--disk-wait"), "{}", err.message);
}

#[test]
fn a_waiting_time_goes_with_every_tool_and_survives_to_args() {
    let words = |list: &[String]| parse_in(&list.iter().map(String::as_str).collect::<Vec<_>>());
    for tool in ["codex", "agy", "claude"] {
        let p = parse_in(&[tool, "--waiting-since", "1798000000", "--", "go"]).unwrap();
        assert_eq!(p.waiting_since, Some(1_798_000_000.0));
        let list = to_args(&p);
        let at = list.iter().position(|a| a == "--waiting-since").unwrap();
        assert_eq!(list[at + 1], "1798000000");
        assert_eq!(words(&list).unwrap(), p);
    }
    let plain = parse_in(&["codex", "--", "go"]).unwrap();
    assert_eq!(plain.waiting_since, None);
    assert!(!to_args(&plain).iter().any(|a| a == "--waiting-since"));
    for wrong in ["soon", "inf", "-1"] {
        let err = parse_in(&["codex", "--waiting-since", wrong, "--", "go"]).unwrap_err();
        let said = err.message;
        assert!(said.contains("--waiting-since"), "{said}");
        assert!(!said.contains("Unknown option"), "{said}");
    }
}

#[test]
fn a_job_says_which_role_it_was_asked_for() {
    let p = parse_in(&["claude", "--for", "review", "--", "go"]).unwrap();
    assert_eq!(p.role.as_deref(), Some("review"));
    let again = parse_in(&to_args(&p).iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
    assert_eq!(again, p);
    assert!(parse_in(&["claude", "--for", "--", "go"]).is_err());
}
