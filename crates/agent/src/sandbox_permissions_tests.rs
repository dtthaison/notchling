#![cfg(unix)]
use super::*;
use crate::permission::{Answer, Permissions, Prompter, Request, Verdict};
use crate::secrets::Masker;
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[test]
fn mode_table() {
    use Gate::*;
    let modes = [Mode::Plan, Mode::Ask, Mode::Edits, Mode::Full];
    for (class, access, expected) in [
        (
            Class::Read,
            Access::Read {
                outside: false,
                sensitive: false,
            },
            [Allow; 4],
        ),
        (
            Class::Read,
            Access::Read {
                outside: true,
                sensitive: false,
            },
            [AskOnce, AskOnce, AskOnce, Allow],
        ),
        (
            Class::Read,
            Access::Read {
                outside: false,
                sensitive: true,
            },
            [AskOnce, AskOnce, AskOnce, Allow],
        ),
        (
            Class::Read,
            Access::Read {
                outside: true,
                sensitive: true,
            },
            [AskOnce, AskOnce, AskOnce, Allow],
        ),
        (
            Class::Edit,
            Access::Edit { outside: false },
            [DenyPlan, Ask, Allow, Allow],
        ),
        (
            Class::Edit,
            Access::Edit { outside: true },
            [DenyPlan, AskOnce, AskOnce, AskOnce],
        ),
        (
            Class::Shell,
            Access::Shell { sandboxed: true },
            [Ask, Ask, Ask, Allow],
        ),
        (
            Class::Shell,
            Access::Shell { sandboxed: false },
            [DenyPlan, AskOnce, AskOnce, AskOnce],
        ),
        (Class::Free, Access::Standard, [Allow; 4]),
        (Class::Question, Access::Standard, [Ask; 4]),
        (Class::WebFetch, Access::Standard, [Ask, Ask, Ask, Allow]),
        (Class::Mcp, Access::Standard, [DenyPlan, Ask, Ask, Allow]),
        (Class::McpRead, Access::Standard, [Ask, Ask, Ask, Allow]),
        (Class::Read, Access::Blocked, [DenyPath; 4]),
        (Class::Edit, Access::Blocked, [DenyPath; 4]),
    ] {
        for (mode, expected) in modes.into_iter().zip(expected) {
            assert_eq!(access.gate(mode, class), expected, "{class:?} in {mode:?}");
        }
    }
}

#[derive(Default)]
struct Confirm(AtomicUsize);

impl Prompter for Confirm {
    fn confirm(&self, _tool: &str, _detail: &str) -> Answer {
        self.0.fetch_add(1, Ordering::SeqCst);
        Answer::Session
    }

    fn ask(&self, _question: &str, _options: &[String]) -> Option<String> {
        None
    }
}

#[test]
fn a_grant_for_bash_never_carries_over_to_unsandboxed_bash() {
    let prompt = Arc::new(Confirm::default());
    let mut permissions = Permissions::new(Mode::Ask, Some(prompt.clone()));
    let request = Request {
        class: Class::Shell,
        tool: "Bash",
        detail: "echo hi",
        grant: "Bash:echo hi".into(),
    };
    for sandboxed in [true, true, false, false] {
        assert_eq!(
            permissions.decide_access(
                &request,
                &Access::Shell { sandboxed },
                &Value::Null,
                &Masker::none(),
                &mut |_, _, _| {},
            ),
            Verdict::Run
        );
    }
    assert_eq!(prompt.0.load(Ordering::SeqCst), 3);
}
