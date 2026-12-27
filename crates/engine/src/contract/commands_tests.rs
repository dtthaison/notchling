use super::*;
use crate::contract::{Tool, ToolCommands};
use crate::sessions::testutil::TempDir;
use crate::tools::agy::AgyCommand;
use serde_json::{json, Value};

const RECORDING: &str = include_str!("../../tests/fixtures/notchling/acp-agy.jsonl");

fn recorded_state() -> Value {
    let update = RECORDING
        .lines()
        .filter_map(|line| line.strip_prefix("< "))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .map(|line| line["params"]["update"].clone())
        .find(|update| update["sessionUpdate"] == "available_commands_update")
        .expect("the recording holds a command list");
    let commands = AgyCommand::parse(update.get("availableCommands"));
    json!({"commands": commands.iter().map(AgyCommand::to_json).collect::<Vec<_>>()})
}

fn named<'a>(commands: &'a [Command], name: &str) -> &'a Command {
    commands
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no {name}"))
}

fn names(commands: &[Command]) -> Vec<&str> {
    commands.iter().map(|c| c.name.as_str()).collect()
}

fn route(tool: Tool, line: &str) -> SlashRoute {
    let (name, args) = split(line);
    tool.slash_route(name, args)
}

#[test]
fn a_line_splits_into_the_name_and_the_rest() {
    assert_eq!(split("/model"), ("model", ""));
    assert_eq!(split("  /mode  plan "), ("mode", "plan"));
    assert_eq!(split("/compact\nkeep tests"), ("compact", "keep tests"));
}

#[test]
fn a_space_after_the_slash_is_read_one_way_everywhere() {
    use crate::control::slash::{opens_menu, word_of};
    assert_eq!(word_of("/ compact keep"), Some("compact"));
    assert_eq!(split("/ compact keep"), ("compact", "keep"));
    assert!(opens_menu("/ plugin"));
    assert_eq!(route(Tool::Notchling, "/ compact"), SlashRoute::Compact);
    assert_eq!(route(Tool::Codex, "/ review"), SlashRoute::Terminal);
}

#[test]
fn every_codex_command_with_a_route_of_its_own_is_listed() {
    let dir = TempDir::new("commands-codex-exit");
    let home = dir.path("home");
    let listed = Tool::Codex
        .commands(&Ground::at(&home, ""))
        .expect("listed");
    for name in ["model", "new", "clear", "delete", "quit", "exit"] {
        assert!(listed.iter().any(|c| c.name == name), "{name}");
    }
}

fn routes_of(tool: Tool) -> &'static [(&'static str, SlashRoute)] {
    use SlashRoute::{App, Compact, Message, Option, Terminal};
    match tool {
        Tool::Claude => &[
            ("/compact", Message),
            ("/review", Message),
            ("/model opus", Message),
            ("/model", Terminal),
            ("/plugin", Terminal),
            ("/chrome", App(AppAction::Chrome)),
            ("/chrome off", App(AppAction::Chrome)),
        ],
        Tool::Codex => &[
            ("/review", Terminal),
            ("/compact", Terminal),
            ("/prompts:fix it", Terminal),
            ("/model", App(AppAction::ModelPicker)),
            ("/new", App(AppAction::NewSession)),
            ("/clear", App(AppAction::NewSession)),
            ("/delete", App(AppAction::DeleteSession)),
            ("/quit", App(AppAction::Nothing)),
            ("/exit", App(AppAction::Nothing)),
        ],
        Tool::Antigravity => &[
            ("/goal ship it", Message),
            ("/compact", Message),
            ("/model", Message),
        ],
        Tool::Notchling => &[
            ("/compact keep", Compact),
            ("/model m1", Option("model")),
            ("/mode plan", Option("mode")),
            ("/effort high", Option("effort")),
            ("/todos", Terminal),
        ],
    }
}

#[test]
fn every_tool_routes_each_kind_of_command() {
    let dir = TempDir::new("commands-routes");
    let home = dir.path("home");
    let state = recorded_state();
    for tool in Tool::PROVIDERS {
        for (line, expected) in routes_of(tool) {
            assert_eq!(route(tool, line), *expected, "{} {line}", tool.name());
        }
        let ground = Ground {
            state: Some(&state),
            ..Ground::at(&home, "")
        };
        let kinds: Vec<&str> = routes_of(tool).iter().map(|(_, r)| r.kind()).collect();
        for command in tool.commands(&ground).expect("listed") {
            let kind = tool.slash_route(&command.name, "").kind();
            assert!(kinds.contains(&kind), "{} /{}", tool.name(), command.name);
        }
    }
}

#[test]
fn every_tool_lists_commands_with_one_line_descriptions() {
    let dir = TempDir::new("commands-every");
    let home = dir.path("home");
    let state = recorded_state();
    for tool in Tool::PROVIDERS {
        let ground = Ground {
            state: Some(&state),
            ..Ground::at(&home, "")
        };
        let listed = tool
            .commands(&ground)
            .unwrap_or_else(|_| panic!("{}", tool.name()));
        assert!(!listed.is_empty(), "{}", tool.name());
        for command in &listed {
            assert!(!command.name.is_empty(), "{}", tool.name());
            assert!(!command.name.starts_with('/'), "{}", command.name);
            assert!(!command.description.contains('\n'), "{}", command.name);
        }
    }
}

#[test]
fn claude_code_says_where_a_command_came_from_and_where_it_goes() {
    let dir = TempDir::new("commands-claude");
    let cwd = dir.path("proj");
    let folder = cwd.join(".claude/commands");
    std::fs::create_dir_all(&folder).expect("dir");
    std::fs::write(folder.join("approve.md"), "Approve it").expect("file");
    let home = dir.path("home");
    let listed = Tool::Claude
        .commands(&Ground::at(&home, &cwd.to_string_lossy()))
        .expect("listed");
    assert_eq!(named(&listed, "approve").source, Source::Custom);
    assert_eq!(named(&listed, "compact").source, Source::BuiltIn);
    assert_eq!(route(Tool::Claude, "/compact keep"), SlashRoute::Message);
    assert_eq!(route(Tool::Claude, "/approve"), SlashRoute::Message);
    assert_eq!(route(Tool::Claude, "/model"), SlashRoute::Terminal);
    assert_eq!(route(Tool::Claude, "/model opus"), SlashRoute::Message);
    assert_eq!(route(Tool::Claude, "/plugin"), SlashRoute::Terminal);
    assert_eq!(
        route(Tool::Claude, "/chrome off"),
        SlashRoute::App(AppAction::Chrome)
    );
}

#[test]
fn codex_lists_its_built_ins_and_the_saved_prompts_and_sends_none_as_text() {
    let dir = TempDir::new("commands-codex");
    let home = dir.path("home");
    let prompts = home.join(".codex/prompts");
    std::fs::create_dir_all(&prompts).expect("dir");
    std::fs::write(
        prompts.join("ship.md"),
        "---\ndescription: Ship it\nargument-hint: \"<branch>\"\n---\nbody",
    )
    .expect("file");
    let listed = Tool::Codex
        .commands(&Ground::at(&home, ""))
        .expect("listed");
    let ship = named(&listed, "prompts:ship");
    assert_eq!(ship.source, Source::Custom);
    assert_eq!(ship.description, "Ship it");
    assert_eq!(ship.argument_hint.as_deref(), Some("<branch>"));
    assert_eq!(named(&listed, "review").source, Source::BuiltIn);
    for command in &listed {
        let routed = Tool::Codex.slash_route(&command.name, "");
        assert_ne!(routed, SlashRoute::Message, "{}", command.name);
    }
    assert_eq!(route(Tool::Codex, "/review"), SlashRoute::Terminal);
    assert_eq!(
        route(Tool::Codex, "/prompts:ship main"),
        SlashRoute::Terminal
    );
    assert_eq!(
        route(Tool::Codex, "/model"),
        SlashRoute::App(AppAction::ModelPicker)
    );
    assert_eq!(
        route(Tool::Codex, "/new"),
        SlashRoute::App(AppAction::NewSession)
    );
    assert_eq!(
        route(Tool::Codex, "/delete"),
        SlashRoute::App(AppAction::DeleteSession)
    );

    let moved = dir.path("elsewhere");
    let ground = Ground {
        codex_home: Some(&moved),
        ..Ground::at(&home, "")
    };
    let listed = Tool::Codex.commands(&ground).expect("listed");
    assert!(!names(&listed).contains(&"prompts:ship"));
}

#[test]
fn antigravity_lists_what_the_session_announced_and_sends_it_as_a_prompt() {
    let dir = TempDir::new("commands-agy");
    let home = dir.path("home");
    let state = recorded_state();
    let ground = Ground {
        state: Some(&state),
        ..Ground::at(&home, "")
    };
    let listed = Tool::Antigravity.commands(&ground).expect("listed");
    assert_eq!(listed.len(), 12);
    assert_eq!(&names(&listed)[..3], ["goal", "compact", "schedule"]);
    assert!(listed.iter().all(|c| c.source == Source::Session));
    assert_eq!(route(Tool::Antigravity, "/goal ship"), SlashRoute::Message);
    assert_eq!(Tool::Antigravity.command_send_by(), SendBy::Op("agy.send"));
}

#[test]
fn antigravity_has_no_list_before_the_session_loaded() {
    let dir = TempDir::new("commands-agy-closed");
    let home = dir.path("home");
    for state in [None, Some(json!({"open": false, "commands": []}))] {
        let ground = Ground {
            state: state.as_ref(),
            ..Ground::at(&home, "")
        };
        assert_eq!(Tool::Antigravity.commands(&ground), Err(NotLoaded::NotOpen));
    }
}

#[test]
fn notchling_agent_sets_options_and_compacts_only_when_it_says_it_can() {
    let dir = TempDir::new("commands-agent");
    let home = dir.path("home");
    let quiet = Tool::Notchling
        .commands(&Ground::at(&home, ""))
        .expect("listed");
    assert_eq!(
        names(&quiet),
        ["compact", "model", "mode", "effort", "todos"]
    );
    assert!(!named(&quiet, "compact").available);
    assert!(named(&quiet, "model").available);

    let state = json!({"compact": true});
    let ground = Ground {
        state: Some(&state),
        ..Ground::at(&home, "")
    };
    let announced = Tool::Notchling.commands(&ground).expect("listed");
    assert!(named(&announced, "compact").available);

    assert_eq!(route(Tool::Notchling, "/compact"), SlashRoute::Compact);
    for option in ["model", "mode", "effort"] {
        assert_eq!(
            route(Tool::Notchling, &format!("/{option} x")),
            SlashRoute::Option(option)
        );
    }
    assert_eq!(route(Tool::Notchling, "/todos"), SlashRoute::Terminal);
}

#[test]
fn a_notchling_agent_that_is_not_open_yet_is_not_said_to_lack_compact() {
    let dir = TempDir::new("commands-agent-closed");
    let home = dir.path("home");
    for (state, available) in [
        (json!({"open": false}), true),
        (json!({"open": true, "loading": true}), true),
        (json!({"open": true}), false),
    ] {
        let ground = Ground {
            state: Some(&state),
            ..Ground::at(&home, "")
        };
        let listed = Tool::Notchling.commands(&ground).expect("listed");
        assert_eq!(named(&listed, "compact").available, available, "{state}");
    }
}

#[test]
fn a_listed_command_is_written_with_its_route() {
    let command = Command::of(
        SlashCommand {
            name: "mode".into(),
            description: "two\nlines".into(),
            argument_hint: None,
        },
        Source::BuiltIn,
    );
    assert_eq!(
        command.to_json(SlashRoute::Option("mode")),
        json!({"name": "mode", "description": "two lines", "argumentHint": null,
            "source": "built_in", "available": true, "route": "option", "option": "mode"})
    );
    assert_eq!(
        command.to_json(SlashRoute::App(AppAction::ModelPicker))["action"],
        "model_picker"
    );
}
