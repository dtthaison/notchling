use super::*;

const OF_THE_USER: [&str; 12] = [
    "PATH",
    "HOME",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_BASE_URL",
    "CLAUDE_CODE_EFFORT_LEVEL",
    "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_PIDS",
];

#[test]
fn a_session_is_known_by_its_own_variables_and_not_by_the_users_settings() {
    for name in [
        "CLAUDECODE",
        "CLAUDE_CODE_SESSION_ID",
        "CLAUDE_CODE_CHILD_SESSION",
        "CLAUDE_JOB_DIR",
        "CLAUDE_PID",
        "CLAUDE_EFFORT",
        "CLAUDE_CODE_SUBAGENT_MODEL",
        "CLAUDE_CODE_MESSAGING_SOCKET",
        "CLAUDE_CODE_MESSAGING_TOKEN",
        "CODEX_THREAD_ID",
        "NOTCHLING_SESSION",
        "NOTCHLING_AGENT_SESSION",
    ] {
        assert!(is_session(name), "{name}");
        assert!(is_session_or_claude_code(name), "{name}");
    }
    for name in OF_THE_USER {
        assert!(!is_session(name), "{name}");
    }
}

#[test]
fn the_wide_test_takes_every_claude_code_variable_and_leaves_the_folder() {
    assert!(is_session_or_claude_code("CLAUDE_CODE_USE_BEDROCK"));
    for name in ["CLAUDE_CONFIG_DIR", "ANTHROPIC_API_KEY", "PATH"] {
        assert!(!is_session_or_claude_code(name), "{name}");
    }
}

#[test]
fn a_cleared_command_gets_the_two_places_that_are_set_and_nothing_else() {
    let passed = |set: &[(&str, &str)]| -> Vec<(String, String)> {
        let mut command = Command::new("x");
        let found = |name: &str| set.iter().find(|(known, _)| *known == name);
        let place = |name: &str| found(name).map(|(_, value)| value.into());
        pass_places_of(command.env_clear().env("KEPT", "1"), place);
        let text = |of: &OsStr| of.to_string_lossy().into_owned();
        let all = command.get_envs();
        all.map(|(name, value)| (text(name), value.map(text).unwrap_or_default()))
            .collect()
    };
    let own = |name: &str, value: &str| (name.to_string(), value.to_string());
    for folder in DEVELOPER_FOLDERS {
        let set = [
            ("TMPDIR", "a place"),
            (DEVELOPER_DIR, folder),
            ("CLAUDE_PID", "1"),
            ("PATH", "a path"),
            ("SDKROOT", "an sdk"),
        ];
        assert_eq!(
            passed(&set),
            [
                own(DEVELOPER_DIR, folder),
                own("KEPT", "1"),
                own("TMPDIR", "a place"),
            ]
        );
        let ends = format!("{folder}/");
        assert_eq!(
            passed(&[(DEVELOPER_DIR, &ends)]),
            [own(DEVELOPER_DIR, folder), own("KEPT", "1")]
        );
    }
    for other in ["a folder of someone", "", "/", "Applications/Xcode.app"] {
        let inside = format!("{}/usr", DEVELOPER_FOLDERS[1]);
        for folder in [other, inside.as_str()] {
            assert_eq!(passed(&[(DEVELOPER_DIR, folder)]), [own("KEPT", "1")]);
        }
    }
    assert_eq!(passed(&[]), [own("KEPT", "1")]);
}

#[test]
fn a_command_drops_the_session_and_what_is_set_afterwards_wins() {
    let mut command = Command::new("x");
    command.env("CLAUDE_PID", "1").env("KEPT", "1");
    drop_from(&mut command).env("CLAUDE_EFFORT", "high");
    let value = |name: &str| {
        command
            .get_envs()
            .find(|(k, _)| *k == OsStr::new(name))
            .map(|(_, v)| v.map(|v| v.to_owned()))
    };
    for name in SESSION_VARIABLES.iter().filter(|n| **n != "CLAUDE_EFFORT") {
        assert_eq!(value(name), Some(None), "{name}");
    }
    assert_eq!(value("CLAUDE_EFFORT"), Some(Some("high".into())));
    assert_eq!(value("KEPT"), Some(Some("1".into())));
    assert_eq!(value("CLAUDE_CODE_OAUTH_TOKEN"), None);
}

#[test]
fn the_process_forgets_the_session_that_started_it() {
    for name in SESSION_VARIABLES {
        std::env::set_var(name, "of the caller");
    }
    std::env::set_var("CLAUDE_CODE_NL_USER_PROBE", "kept");
    drop_own();
    for name in SESSION_VARIABLES {
        assert_eq!(std::env::var_os(name), None, "{name}");
    }
    assert_eq!(
        std::env::var("CLAUDE_CODE_NL_USER_PROBE").as_deref(),
        Ok("kept")
    );
}
