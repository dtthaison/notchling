use notchling_engine::sessions::Agent;

use super::*;

const TOOLS: [Tool; 4] = [
    Tool::Claude,
    Tool::Codex,
    Tool::Antigravity,
    Tool::Notchling,
];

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

fn state(session: &Session) -> SessionState<'_> {
    SessionState {
        session,
        open: false,
        working: false,
        elsewhere: false,
        desktop: false,
        job_over: false,
        job_unsure: false,
        job_continued: false,
    }
}

#[test]
fn actions_availability_across_tools() {
    assert!(!crate::chat::used::is_draft("s1"));
    assert!(actions().next().is_some());

    for tool in TOOLS {
        let s = session(tool, agent(AgentTarget::Job("j1".into())));
        let st = state(&s);

        for action in actions() {
            if let Err(reason) = MenuAction::new(action, &st).availability(&st) {
                assert!(!reason.is_empty(), "{tool:?} {action:?} gave empty reason");
            }
        }

        for action in [
            SessionAction::Close,
            SessionAction::Remove,
            SessionAction::OpenFolder,
            SessionAction::Reveal,
        ] {
            assert_eq!(
                MenuAction::new(action, &st).availability(&st),
                Ok(()),
                "{tool:?} {action:?} expected Ok"
            );
        }

        let running = SessionState {
            open: true,
            working: true,
            ..st
        };
        assert_eq!(
            MenuAction::new(SessionAction::Stop, &running).availability(&running),
            Ok(()),
            "{tool:?} Stop expected Ok"
        );
        assert_eq!(
            MenuAction::new(SessionAction::Stop, &st).availability(&st),
            Err(t::chat::session_already_stopped()),
            "{tool:?} Stop expected Err"
        );

        let mut draft_agent = agent(AgentTarget::Job("j1".into()));
        draft_agent.id = "codex-new:draft".into();
        assert!(crate::chat::used::is_draft(&draft_agent.id));
        let draft_session = session(tool, draft_agent);
        let draft_state = state(&draft_session);

        for action in [
            SessionAction::Stop,
            SessionAction::Resume,
            SessionAction::Remove,
        ] {
            let err = MenuAction::new(action, &draft_state)
                .availability(&draft_state)
                .expect_err(&format!("{tool:?} {action:?} on draft expected Err"));
            assert!(
                !err.is_empty(),
                "{tool:?} {action:?} on draft gave empty reason"
            );
        }
    }
}

fn resumable() -> AgentTarget {
    AgentTarget::Resume {
        session_id: "abc".into(),
        cwd: "/srv/api".into(),
    }
}

#[test]
fn continue_on_is_offered_for_claude_and_codex_only() {
    for tool in [Tool::Claude, Tool::Codex] {
        let s = session(tool, agent(resumable()));
        let st = state(&s);
        assert_eq!(
            MenuAction::new(SessionAction::Continue, &st).availability(&st),
            Ok(()),
            "{tool:?}"
        );
    }
    for tool in [Tool::Antigravity, Tool::Notchling] {
        let s = session(tool, agent(resumable()));
        let st = state(&s);
        assert_eq!(
            MenuAction::new(SessionAction::Continue, &st).availability(&st),
            Err(t::chat::continue_unavailable()),
            "{tool:?}"
        );
    }
    let s = session(Tool::Claude, agent(AgentTarget::Job("j1".into())));
    let st = state(&s);
    assert_eq!(
        MenuAction::new(SessionAction::Continue, &st).availability(&st),
        Err(t::chat::session_resume_ended())
    );
}

#[test]
fn rename_is_offered_for_every_started_session_of_every_tool() {
    for tool in TOOLS {
        for target in [AgentTarget::Job("j1".into()), resumable()] {
            let s = session(tool, agent(target));
            let idle = state(&s);
            let busy = SessionState {
                open: true,
                working: true,
                ..idle
            };
            for st in [idle, busy] {
                assert_eq!(
                    MenuAction::new(SessionAction::Rename, &st).availability(&st),
                    Ok(()),
                    "{tool:?}"
                );
            }
        }
        let mut draft = agent(AgentTarget::Job("j1".into()));
        draft.id = "codex-new:draft".into();
        let s = session(tool, draft);
        let st = state(&s);
        assert_eq!(
            MenuAction::new(SessionAction::Rename, &st).availability(&st),
            Err(t::chat::session_action_not_started()),
            "{tool:?}"
        );
    }
    let s = session(Tool::Codex, agent(AgentTarget::Job("j1".into())));
    let elsewhere = SessionState {
        elsewhere: true,
        ..state(&s)
    };
    assert_eq!(
        MenuAction::new(SessionAction::Rename, &elsewhere).availability(&elsewhere),
        Ok(())
    );
}

#[test]
fn continue_on_has_its_menu_word_and_a_row_id() {
    let s = session(Tool::Claude, agent(AgentTarget::Job("j1".into())));
    let item = MenuAction::new(SessionAction::Continue, &state(&s));
    assert_eq!((item.id, item.label), ("row-continue", "Continue On…"));
    assert!(actions().any(|a| a == SessionAction::Continue));
}

#[test]
fn remove_is_offered_for_an_antigravity_app_session_unless_it_runs() {
    let s = session(Tool::Antigravity, agent(AgentTarget::Job("j1".into())));
    let app = SessionState {
        desktop: true,
        ..state(&s)
    };
    let remove = MenuAction::new(SessionAction::Remove, &app);
    assert_eq!(remove.label, t::chat::remove_session());
    assert_eq!(remove.availability(&app), Ok(()));
    for (running, why) in [
        (
            SessionState {
                working: true,
                ..state(&s)
            },
            t::chat::session_remove_running(),
        ),
        (
            SessionState {
                elsewhere: true,
                ..state(&s)
            },
            t::chat::session_action_outside(),
        ),
    ] {
        assert_eq!(remove.availability(&running), Err(why));
    }
    assert_eq!(tool::adapter(&s).remove_note(), t::chat::remove_agy_note());
    assert!(!t::chat::remove_agy_note().contains("permanently"));
}
