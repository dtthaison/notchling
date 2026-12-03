use super::*;

const KEPT: &str = "kept 86a21269 — its worktree is still at “/work/app/.claude/worktrees/feat-x”\n  The worktree has uncommitted changes. Deleting it would lose them.\n  commit or stash them and run 'claude rm 86a21269' again, or remove the session from 'claude agents' (ctrl+x twice) to discard them\n";

fn rm_plan() -> Plan {
    Plan {
        steps: vec![Step::Run(RunStep {
            command: Command::new(&["claude", "rm", "86a21269"]),
            timeout_secs: 120,
            expect: Expect::ExitZero,
            required: true,
            keep_going: false,
            pause_after_ms: 0,
        })],
        outcome: Outcome::Done,
    }
}

fn kept() -> Kept {
    Kept {
        job: "86a21269".into(),
        worktree: Some("/work/app/.claude/worktrees/feat-x".into()),
        why: "The worktree has uncommitted changes. Deleting it would lose them.".into(),
    }
}

#[test]
fn the_kept_answer_is_read_for_its_job_worktree_and_reason() {
    assert_eq!(kept::kept_in(KEPT), Some(kept()));
    let plain = "kept 86a21269 — its worktree is still at \"/w/x\"\n  Unpushed commits.\n";
    let found = kept::kept_in(plain).unwrap();
    assert_eq!(found.worktree.as_deref(), Some("/w/x"));
    assert_eq!(found.why, "Unpushed commits.");
    let bare = kept::kept_in("kept 86a21269\n  Still busy.\n").unwrap();
    assert_eq!(bare.worktree, None);
    assert_eq!(kept::kept_in("removed 86a21269\n"), None);
    assert_eq!(kept::kept_in(""), None);
}

#[test]
fn a_kept_job_is_an_error_whatever_the_exit_code() {
    for code in [0, 1] {
        let fake = FakeLauncher::new();
        fake.push_output(Ok(LaunchOutput::failed(code, KEPT)));
        assert_eq!(
            execute(&rm_plan(), &fake, &|_| {}),
            Err(ControlError::Kept(kept())),
            "exit {code}"
        );
    }
}

#[test]
fn a_clean_rm_still_succeeds() {
    let fake = FakeLauncher::new();
    fake.push_output(Ok(LaunchOutput::ok("removed 86a21269\n")));
    assert!(execute(&rm_plan(), &fake, &|_| {}).is_ok());
}
