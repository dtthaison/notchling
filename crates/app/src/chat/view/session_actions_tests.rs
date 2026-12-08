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
