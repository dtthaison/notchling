use super::plan_reader::{
    fence_tools, flag_names, settings_json, start_args, Grant, ReaderStart,
    NEVER_TOOLS,
};
use super::templates;
use serde_json::{json, Value};

const FIXTURE: &str = include_str!("../../tests/fixtures/bots/plan-reader.json");
const FLAGS: &str = include_str!("../../tests/fixtures/bots/claude-flags.txt");
const HOOK: &str = "/Applications/Notchling.app/Contents/MacOS/notchling hook --bot-run run-1";

fn planner() -> Grant<'static> {
    let bot = templates::planner();
    Grant {
        tools: bot.tools,
        commands: bot.commands,
    }
}

fn start() -> ReaderStart<'static> {
    ReaderStart {
        model: "opus",
        effort: "xhigh",
        name: "plan-item-1",
        settings_path: "/tmp/nl-bots/run-1/settings.json",
        session_id: None,
    }
}

#[test]
fn the_arguments_and_settings_match_the_fixture() {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let args = start_args(&start(), &planner());
    assert_eq!(json!(args), fixture["args"]);
    assert_eq!(settings_json(HOOK), fixture["settings"]);
}

#[test]
fn every_flag_used_is_one_the_recorded_help_names() {
    let mut args = start_args(
        &ReaderStart {
            session_id: Some("0f3a8c1e-2b4d-4e6f-8a9b-1c2d3e4f5a6b"),
            ..start()
        },
        &planner(),
    );
    args.push("--bg".to_string());
    for flag in flag_names(&args) {
        assert!(FLAGS.contains(flag), "{flag}");
    }
}

#[test]
fn a_session_id_is_passed_only_when_chosen() {
    assert!(!start_args(&start(), &planner())
        .iter()
        .any(|a| a == "--session-id"));
    let chosen = ReaderStart {
        session_id: Some("0f3a8c1e-2b4d-4e6f-8a9b-1c2d3e4f5a6b"),
        ..start()
    };
    let args = start_args(&chosen, &planner());
    let at = args.iter().position(|a| a == "--session-id").unwrap();
    assert_eq!(args[at + 1], "0f3a8c1e-2b4d-4e6f-8a9b-1c2d3e4f5a6b");
}

#[test]
fn an_empty_model_or_name_leaves_its_flag_out() {
    let bare = ReaderStart {
        model: "",
        effort: "",
        name: "",
        ..start()
    };
    let args = start_args(&bare, &planner());
    for flag in ["--model", "--effort", "--name"] {
        assert!(!args.iter().any(|a| a == flag), "{flag}");
    }
}

#[test]
fn no_flag_loosens_the_reader() {
    let args = start_args(&start(), &planner());
    for bad in [
        "--dangerously-skip-permissions",
        "--allow-dangerously-skip-permissions",
        "--allowedTools",
        "--add-dir",
        "--mcp-config",
        "--plugin-dir",
        "--bare",
    ] {
        assert!(!args.iter().any(|a| a == bad), "{bad}");
    }
    let at = args.iter().position(|a| a == "--permission-mode").unwrap();
    assert_eq!(args[at + 1], "dontAsk");
}

#[test]
fn the_grant_decides_the_tools_and_rules() {
    let grant = planner();
    assert_eq!(fence_tools(&grant), ["Read", "Grep", "Glob", "Bash"]);
    let read_only = Grant {
        tools: &["Read"],
        commands: &[],
    };
    assert_eq!(fence_tools(&read_only), ["Read"]);
}

#[test]
fn a_tool_outside_the_reader_set_is_never_carried() {
    let wide = Grant {
        tools: &["Read", "Edit", "Write", "mcp__x__y"],
        commands: &[],
    };
    assert_eq!(fence_tools(&wide), ["Read"]);
    let settings = settings_json(HOOK);
    assert!(settings["permissions"].get("allow").is_none());
    for tool in NEVER_TOOLS {
        assert!(settings["permissions"]["deny"]
            .as_array()
            .unwrap()
            .contains(&json!(tool)));
    }
}

#[test]
fn the_planner_template_grants_the_reader_set_only() {
    let bot = templates::planner();
    for tool in bot.tools {
        assert!(["Read", "Grep", "Glob"].contains(tool), "{tool}");
    }
    assert!(bot.commands.contains(&"git log"));
    assert!(bot.commands.contains(&"rg"));
}

#[test]
fn the_settings_grant_nothing_and_keep_the_hooks_on() {
    let settings = settings_json(HOOK);
    assert!(settings["permissions"].get("allow").is_none());
    assert_eq!(settings["permissions"]["defaultMode"], "dontAsk");
    assert_eq!(settings["disableAllHooks"], false);
    assert_eq!(
        settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
        HOOK
    );
}

#[test]
fn only_the_project_settings_are_loaded() {
    let args = start_args(&start(), &planner());
    let at = args.iter().position(|a| a == "--setting-sources").unwrap();
    assert_eq!(args[at + 1], "project");
}
