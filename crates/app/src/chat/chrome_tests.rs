use notchling_engine::chrome::flow::{Done, Need, Phase, Step, Wait};
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget, NodeRef};
use serde_json::{json, Value};

use super::chrome::{
    applies_next_turn, command, next_turn_note, offered, parse, Act, Applied, Sheet, State, Status,
    Task, NOTE_MS, POLL_MS,
};
use super::data::{Session, Tool};
use crate::acting::{ops, Request};

fn agent(target: AgentTarget) -> Agent {
    Agent {
        id: "s1".into(),
        name: "job".into(),
        project: "api".into(),
        cwd: "/srv/api".into(),
        group: AgentGroup::Working,
        label: "Working".into(),
        detail: None,
        since_ms: 1,
        target,
        suggested_reply: None,
        transcript_path: None,
        host: "Background".into(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

fn session(tool: Tool, agent: Agent) -> Session {
    Session {
        agent,
        tool,
        transcript: None,
    }
}

fn reply(task: Value, on: Option<bool>) -> Value {
    json!({"offered": true, "task": task,
        "detected": {"on": on, "basis": "flag", "default_enabled": null}})
}

fn status(task: Value, on: Option<bool>) -> Status {
    parse(&reply(task, on)).unwrap()
}

#[test]
fn the_menu_item_is_only_for_tools_with_a_chrome_adapter_on_this_mac() {
    let job = || agent(AgentTarget::Job("j1".into()));
    assert!(offered(&session(Tool::Claude, job())));
    assert!(!offered(&session(Tool::Antigravity, job())));
    assert!(!offered(&session(Tool::Notchling, job())));
    assert!(!offered(&session(
        Tool::Claude,
        agent(AgentTarget::Process(42))
    )));
    let mut headless = job();
    headless.headless = true;
    assert!(!offered(&session(Tool::Claude, headless)));
    let mut shell = job();
    shell.command = Some("npm run dev".into());
    assert!(!offered(&session(Tool::Claude, shell)));
    let mut remote = job();
    remote.node = Some(NodeRef {
        id: "n1".into(),
        name: "worker".into(),
        online: true,
    });
    assert!(!offered(&session(Tool::Claude, remote)));
}

#[test]
fn a_codex_session_is_offered_chrome_unless_it_is_a_draft_or_on_another_machine() {
    let row = |id: &str| {
        let mut a = agent(AgentTarget::Process(0));
        a.id = id.into();
        a
    };
    let codex = session(Tool::Codex, row("codex:abc"));
    assert!(offered(&codex));
    assert!(applies_next_turn(&codex));
    assert!(!applies_next_turn(&session(
        Tool::Claude,
        agent(AgentTarget::Job("j1".into()))
    )));
    assert!(!offered(&session(Tool::Codex, row("codex-new:u1"))));
    let mut remote = row("codex:abc");
    remote.node = Some(NodeRef {
        id: "n1".into(),
        name: "worker".into(),
        online: true,
    });
    assert!(!offered(&session(Tool::Codex, remote)));
}

#[test]
fn the_next_turn_request_names_the_codex_op_and_the_note_says_when() {
    let request = Request::chrome_next_turn("codex:abc", true);
    assert_eq!(request.op, ops::CODEX_CHROME);
    assert_eq!(request.args, json!({"id": "codex:abc", "on": true}));
    assert_ne!(next_turn_note(true), next_turn_note(false));
    assert!(next_turn_note(true).contains("next turn"));
}

#[test]
fn the_requests_go_through_the_command_op_and_the_quiet_read() {
    let on = Request::chrome("s1", true, false);
    assert_eq!(on.op, ops::SESSION_COMMAND);
    assert_eq!(on.args, json!({"id": "s1", "command": "/chrome"}));
    let off = Request::chrome("s1", false, false);
    assert_eq!(off.args["command"], "/chrome off");
    let forced = Request::chrome("s1", true, true);
    assert_eq!(forced.args["force"], true);
    assert_eq!(command(true), "/chrome");
    let read = Request::chrome_state("s1", false);
    assert_eq!(read.op, ops::SESSION_CHROME);
    assert_eq!(read.args, json!({"id": "s1"}));
    assert_eq!(Request::chrome_state("s1", true).args["ack"], true);
}

#[test]
fn the_daemons_state_is_read_with_its_task_and_detected_choice() {
    let parsed = status(
        json!({"phase": "working", "step": "restarting", "on": true, "since_ms": 7}),
        Some(false),
    );
    assert!(parsed.offered);
    assert_eq!(parsed.on, Some(false));
    assert_eq!(
        parsed.task,
        Some(Task {
            on: true,
            phase: Phase::Working {
                step: Step::Restarting
            },
            since_ms: 7
        })
    );
    let idle = parse(&json!({"offered": true, "task": null, "detected": {"on": null}})).unwrap();
    assert_eq!(idle.task, None);
    assert_eq!(idle.on, None);
    assert_eq!(parse(&json!({"nope": 1})), None);
}

#[test]
fn the_notes_say_what_is_happening_in_plain_words() {
    let note = |phase: Phase, on: bool| {
        Task {
            on,
            phase,
            since_ms: 0,
        }
        .note()
        .unwrap()
    };
    assert_eq!(
        note(
            Phase::Working {
                step: Step::Checking
            },
            true
        ),
        "Turning on Chrome… the session restarts if it has to, and the conversation is kept"
    );
    assert_eq!(
        note(
            Phase::Working {
                step: Step::Checking
            },
            false
        ),
        "Turning off Chrome… the session restarts if it has to, and the conversation is kept"
    );
    assert!(note(
        Phase::Working {
            step: Step::Restarting
        },
        true
    )
    .contains("restarting"));
    assert_eq!(
        note(Phase::Waiting { why: Wait::Turn }, true),
        "Waiting for the turn to end"
    );
    assert_eq!(
        note(
            Phase::Done {
                result: Done::AlreadyOn
            },
            true
        ),
        "Chrome is on for this session"
    );
    assert_eq!(note(Phase::Done { result: Done::On }, true), "Chrome is on");
    assert_eq!(
        note(Phase::Done { result: Done::Off }, false),
        "Chrome is off"
    );
}

#[test]
fn chrome_already_on_is_a_note_and_never_a_sheet() {
    let mut state = State::default();
    let done = status(
        json!({"phase": "done", "result": "already_on", "on": true, "since_ms": 1}),
        Some(true),
    );
    assert_eq!(state.apply("s1", &done, 1_000), Applied::Finished);
    assert_eq!(
        state.note("s1", 1_000).as_deref(),
        Some("Chrome is on for this session")
    );
    assert_eq!(state.note("s1", 1_000 + NOTE_MS + 1), None);
    assert_eq!(state.on.get("s1"), Some(&true));
    assert!(state.active().is_empty());
}

#[test]
fn chrome_off_turns_on_with_progress_and_no_sheet() {
    let mut state = State::default();
    state.begin("s1", true, 10);
    assert_eq!(
        state.note("s1", 11).as_deref(),
        Some("Turning on Chrome… the session restarts if it has to, and the conversation is kept")
    );
    assert_eq!(state.active(), vec!["s1".to_owned()]);
    let restarting = status(
        json!({"phase": "working", "step": "restarting", "on": true, "since_ms": 12}),
        Some(false),
    );
    assert_eq!(state.apply("s1", &restarting, 20), Applied::Working);
    assert!(state.note("s1", 21).unwrap().contains("restarting"));
    let done = status(
        json!({"phase": "done", "result": "on", "on": true, "since_ms": 30}),
        Some(true),
    );
    assert_eq!(state.apply("s1", &done, 40), Applied::Finished);
    assert_eq!(state.note("s1", 41).as_deref(), Some("Chrome is on"));
    assert!(state.active().is_empty());
    assert_eq!(state.on.get("s1"), Some(&true));
}

#[test]
fn a_turn_in_the_way_is_waited_out_like_a_queued_reply() {
    let mut state = State::default();
    state.begin("s1", true, 0);
    let waiting = status(
        json!({"phase": "waiting", "why": "turn", "on": true, "since_ms": 1}),
        Some(false),
    );
    assert_eq!(state.apply("s1", &waiting, 5), Applied::Working);
    assert_eq!(
        state.note("s1", 6).as_deref(),
        Some("Waiting for the turn to end")
    );
    assert!(state.due(POLL_MS + 1));
    assert!(!state.due(0));
}

#[test]
fn only_something_for_the_person_opens_the_sheet_with_its_fix() {
    let mut state = State::default();
    state.begin("s1", true, 0);
    let needs = status(
        json!({"phase": "needs_you", "need": {"need": "not_connected"}, "on": true, "since_ms": 9}),
        Some(false),
    );
    let Applied::Needs(sheet) = state.apply("s1", &needs, 10) else {
        panic!("the sheet opens");
    };
    assert_eq!(sheet.need, Some(Need::NotConnected));
    assert!(sheet.wanted_on);
    assert_eq!(sheet.acts(), vec![Act::TryAgain]);
    assert!(sheet.problem().unwrap().contains("isn't connected"));
    assert!(state.active().is_empty());
    assert_eq!(state.note("s1", 11), None);
}

#[test]
fn each_need_names_its_fix_and_its_buttons() {
    let sheet = |need: Option<Need>, on: Option<bool>| Sheet {
        session: "s1".into(),
        on,
        wanted_on: true,
        need,
    };
    let no_extension = sheet(Some(Need::NoExtension), Some(false));
    assert!(no_extension.problem().unwrap().contains("Web Store"));
    assert_eq!(no_extension.acts(), vec![Act::TryAgain]);
    let tasks = sheet(Some(Need::Tasks { count: 2 }), Some(false));
    assert!(tasks.problem().unwrap().contains("2 background tasks"));
    assert_eq!(tasks.acts(), vec![Act::TurnOnAnyway, Act::TryAgain]);
    let mcp = sheet(Some(Need::TurnedOffInMcp), Some(false));
    assert_eq!(mcp.acts(), vec![Act::OpenTerminal, Act::TryAgain]);
    let failed = sheet(
        Some(Need::Failed {
            text: "Claude Code started without Chrome.".into(),
        }),
        Some(false),
    );
    assert!(failed.problem().unwrap().contains("started without Chrome"));
    assert_eq!(failed.acts(), vec![Act::TryAgain, Act::OpenTerminal]);
    let busy = sheet(Some(Need::Busy { why: Wait::Box }), None);
    assert!(busy.problem().unwrap().contains("message box"));
    assert_eq!(sheet(None, Some(true)).acts(), vec![Act::TurnOff]);
    assert_eq!(sheet(None, Some(false)).acts(), vec![Act::TurnOn]);
    assert_eq!(sheet(None, Some(true)).status(), "On for this session");
    assert_eq!(sheet(None, Some(false)).status(), "Off for this session");
    assert_eq!(sheet(None, None).status(), "Not known yet");
}

#[test]
fn the_help_lines_say_install_sign_in_and_one_profile() {
    let sheet = Sheet {
        session: "s1".into(),
        on: Some(false),
        wanted_on: true,
        need: None,
    };
    let [install, account, profiles] = sheet.help();
    assert!(install.contains("Chrome Web Store"));
    assert!(account.contains("same Claude account"));
    assert!(profiles.contains("Several Chrome profiles"));
}

#[test]
fn turning_off_with_background_work_offers_turn_off_anyway_not_turn_on() {
    let off = |need: Need| Sheet {
        session: "s1".into(),
        on: Some(true),
        wanted_on: false,
        need: Some(need),
    };
    assert_eq!(
        off(Need::Tasks { count: 1 }).acts(),
        vec![Act::TurnOffAnyway, Act::TryAgain]
    );
    assert_eq!(
        off(Need::TasksUnknown).acts(),
        vec![Act::TurnOffAnyway, Act::TryAgain]
    );
    assert_eq!(Act::TurnOffAnyway.label(), "Turn Off Anyway");
    let on = Sheet {
        wanted_on: true,
        ..off(Need::TasksUnknown)
    };
    assert_eq!(on.acts(), vec![Act::TurnOnAnyway, Act::TryAgain]);
    assert!(on.problem().unwrap().contains("can't tell"));
}

#[test]
fn the_sheet_never_says_on_above_a_problem_that_means_it_is_not() {
    let mut state = State::default();
    state.begin("s1", true, 0);
    let needs = status(
        json!({"phase": "needs_you", "need": {"need": "not_connected"}, "on": true, "since_ms": 9}),
        Some(true),
    );
    let Applied::Needs(sheet) = state.apply("s1", &needs, 10) else {
        panic!("the sheet opens");
    };
    assert_eq!(sheet.on, Some(false));
    assert_eq!(sheet.status(), "Off for this session");
    assert_eq!(state.on.get("s1"), Some(&false));
    state.begin("s1", false, 20);
    let tasks = status(
        json!({"phase": "needs_you", "need": {"need": "tasks", "count": 2}, "on": false, "since_ms": 9}),
        Some(true),
    );
    let Applied::Needs(sheet) = state.apply("s1", &tasks, 30) else {
        panic!("the sheet opens");
    };
    assert_eq!(sheet.on, Some(true));
    assert_eq!(state.on.get("s1"), Some(&true));
}

#[test]
fn a_finished_task_sets_the_checkmark_from_its_result_even_when_nothing_was_detected() {
    let mut state = State::default();
    let done = status(
        json!({"phase": "done", "result": "already_on", "on": true, "since_ms": 1}),
        None,
    );
    assert_eq!(state.apply("s1", &done, 1), Applied::Finished);
    assert_eq!(state.on.get("s1"), Some(&true));
    let off = status(
        json!({"phase": "done", "result": "off", "on": false, "since_ms": 1}),
        Some(true),
    );
    assert_eq!(state.apply("s1", &off, 2), Applied::Finished);
    assert_eq!(state.on.get("s1"), Some(&false));
}

#[test]
fn a_cancelled_task_ends_quietly_and_is_acknowledged() {
    let mut state = State::default();
    state.begin("s1", true, 0);
    let cancelled = status(
        json!({"phase": "cancelled", "on": true, "since_ms": 1}),
        Some(false),
    );
    assert_eq!(state.apply("s1", &cancelled, 5), Applied::Finished);
    assert_eq!(state.note("s1", 6), None);
    assert!(state.active().is_empty());
}

fn base_commands() -> Vec<notchling_engine::control::slash::SlashCommand> {
    notchling_engine::control::slash::built_ins()
}

#[test]
fn typing_a_slash_suggests_chrome_and_chrome_off_for_sessions_notchling_can_restart() {
    use super::chrome::{commands_for, spaced, suggestions};
    use super::slash_menu::SlashMenu;
    let job = session(Tool::Claude, agent(AgentTarget::Job("j1".into())));
    let commands = commands_for(&job, &base_commands());
    let menu = SlashMenu::default();
    let names = |text: &str| -> Vec<String> {
        menu.rows(text, &commands)
            .into_iter()
            .map(|c| c.name)
            .collect()
    };
    assert_eq!(names("/chr"), ["chrome", "chrome off"]);
    assert_eq!(names("/chrome"), ["chrome", "chrome off"]);
    assert!(names("/").len() <= super::slash_menu::ROWS);
    let rows = menu.rows("/chrome", &commands);
    assert_eq!(rows[0].description, "Turn on Chrome for this session");
    assert_eq!(rows[1].description, "Turn off Chrome for this session");
    assert_eq!(suggestions().len(), 2);
    assert_eq!(
        commands.iter().filter(|c| c.name == "chrome").count(),
        1,
        "the built-in entry is replaced, not doubled"
    );
    assert_eq!(spaced("/chrome o").len(), 1);
    assert_eq!(spaced("/chrome o")[0].name, "chrome off");
    assert!(spaced("/chrome ").is_empty());
    assert!(spaced("/chrome off").is_empty());
    assert!(spaced("/chrome off ").is_empty());
    assert!(spaced("/chrome x").is_empty());
    assert!(spaced("/chromebook o").is_empty());
}

#[test]
fn other_sessions_do_not_see_chrome_in_the_list() {
    use super::chrome::commands_for;
    use super::slash_menu::SlashMenu;
    let menu = SlashMenu::default();
    let hidden = |s: Session| -> usize {
        let commands = commands_for(&s, &base_commands());
        menu.rows("/chr", &commands)
            .into_iter()
            .filter(|c| c.name.starts_with("chrome"))
            .count()
    };
    assert_eq!(
        hidden(session(Tool::Claude, agent(AgentTarget::Process(7)))),
        0
    );
    assert_eq!(
        hidden(session(Tool::Codex, agent(AgentTarget::Process(0)))),
        0
    );
    let mut remote = agent(AgentTarget::Job("j1".into()));
    remote.node = Some(NodeRef {
        id: "n1".into(),
        name: "m2".into(),
        online: true,
    });
    assert_eq!(hidden(session(Tool::Claude, remote)), 0);
    let mut headless = agent(AgentTarget::Job("j1".into()));
    headless.headless = true;
    assert_eq!(hidden(session(Tool::Claude, headless)), 0);
    assert_eq!(
        hidden(session(Tool::Claude, agent(AgentTarget::Job("j1".into())))),
        2
    );
}

#[test]
fn a_transient_poll_error_keeps_the_task_and_five_in_a_row_give_it_up() {
    let mut state = State::default();
    state.begin("s1", true, 0);
    for _ in 0..4 {
        assert!(!state.poll_failed("s1"));
        assert_eq!(state.active(), vec!["s1".to_owned()]);
    }
    let working = status(
        json!({"phase": "working", "step": "checking", "on": true, "since_ms": 1}),
        Some(false),
    );
    assert_eq!(state.apply("s1", &working, 5), Applied::Working);
    for _ in 0..4 {
        assert!(!state.poll_failed("s1"), "an answer resets the count");
    }
    assert!(state.poll_failed("s1"));
    assert!(state.active().is_empty());
}
