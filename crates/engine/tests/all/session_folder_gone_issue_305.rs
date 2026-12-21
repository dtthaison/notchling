use notchling_engine::control::plan::Command;
use notchling_engine::control::{LaunchError, Launcher, RealLauncher};
use notchling_engine::tools::acp::process::{RealSpawner as AcpSpawner, Spawner};
use notchling_engine::tools::codex::plan::TurnSpec;
use notchling_engine::tools::codex::process::{RealSpawner as CodexSpawner, ToolSpawner};
use std::path::PathBuf;
use std::time::Duration;

fn gone_folder(tag: &str) -> String {
    crate::common::install_words();
    std::env::temp_dir()
        .join(format!("nl-issue-305-{}-{tag}", std::process::id()))
        .join("deleted-project")
        .to_string_lossy()
        .into_owned()
}

fn says_gone(message: &str, folder: &str) {
    assert!(message.contains("folder is gone"), "{message}");
    assert!(message.contains(folder), "{message}");
    assert!(!message.contains("os error"), "{message}");
    assert!(!message.contains("No such file"), "{message}");
}

#[test]
fn an_acp_session_in_a_deleted_folder_says_the_folder_is_gone() {
    let folder = gone_folder("acp");
    let spawner = AcpSpawner::new(&std::env::temp_dir());
    let error = spawner
        .spawn(
            "/bin/sh",
            &["-c".to_string(), "exit 0".to_string()],
            &folder,
        )
        .err()
        .expect("no folder, no process");
    says_gone(&error, &folder);
}

#[test]
fn a_codex_turn_in_a_deleted_folder_says_the_folder_is_gone() {
    let folder = gone_folder("codex");
    let spec = TurnSpec {
        program: PathBuf::from("/bin/sh"),
        args: vec!["-c".into(), "exit 0".into()],
        cwd: folder.clone(),
        env: Vec::new(),
        own_group: false,
        stdin: None,
        keep_fd: None,
    };
    let error = CodexSpawner
        .spawn(&spec)
        .err()
        .expect("no folder, no process");
    says_gone(&error.to_string(), &folder);
}

#[test]
fn a_claude_command_in_a_deleted_folder_says_the_folder_is_gone() {
    let folder = gone_folder("claude");
    let launcher = RealLauncher::with_claude(PathBuf::from("/bin/sh"));
    let command = Command::new(&["sh", "-c", "exit 0"]).in_dir(&folder);
    let error = launcher
        .run(&command, Duration::from_secs(5))
        .expect_err("no folder, no process");
    assert!(matches!(error, LaunchError::Spawn(_)), "{error}");
    says_gone(&error.to_string(), &folder);
}
