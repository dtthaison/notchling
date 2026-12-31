use super::{bridge_listen, shells_ops};
use crate::acting::Acting;
use crate::consent_testkit::{agent_caller, verified};
use crate::daemon::BridgeListen;
use crate::identity::{Identifier, Launches};
use crate::inbox_ops_tests::rig as inbox_rig;
use crate::layout::Layout;
use crate::op_group::OpGroup;
use crate::shells_ops::ShellsOps;
use crate::shells_watch::{Candidate, Candidates, ShellsWatch};
use crate::vault_caller::SystemProcesses;
use notchling_engine::transcript::conversation;
use notchling_local_api::{bind_identity, ops};
use serde_json::json;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::sync::{Arc, Mutex, OnceLock};

const USUAL: (u16, u16) = (1000, 1001);
const SESSION: &str = "5e5510aa-0000-4000-8000-000000000088";

#[test]
fn only_any_from_a_cargo_build_over_a_data_root_moves_the_bridge_to_loopback() {
    let any = BridgeListen {
        lan: 0,
        tunnel: 0,
        loopback_only: true,
    };
    let usual = BridgeListen {
        lan: USUAL.0,
        tunnel: USUAL.1,
        loopback_only: false,
    };
    for value in [
        None,
        Some(""),
        Some("ANY"),
        Some("any "),
        Some("0,0"),
        Some("any"),
    ] {
        for dev_build in [false, true] {
            for fixture in [false, true] {
                let asked = value == Some("any") && dev_build && fixture;
                assert_eq!(
                    bridge_listen(value.map(OsStr::new), dev_build, fixture, USUAL),
                    if asked { any } else { usual },
                    "{value:?}, dev build {dev_build}, data root {fixture}"
                );
            }
        }
    }
}

#[test]
#[cfg(target_os = "macos")]
fn a_sign_in_page_counts_as_open_only_when_open_says_so() {
    use super::open_page;
    use notchling_engine::control::{FakeLauncher, LaunchError, LaunchOutput};
    let url = "https://claude.com/cai/oauth/authorize?x=1";
    let launcher = FakeLauncher::new();
    launcher.push_output(Ok(LaunchOutput::ok("")));
    launcher.push_output(Ok(LaunchOutput::failed(1, "")));
    launcher.push_output(Err(LaunchError::Timeout(15)));
    let opened: Vec<bool> = (0..3).map(|_| open_page(&launcher, url)).collect();
    assert_eq!(opened, [true, false, false]);
    let commands = launcher.commands();
    assert!(commands.iter().all(|c| c.argv.last().unwrap() == url));
}

#[test]
fn ports_given_in_code_stay_as_they_are() {
    assert_eq!(
        bridge_listen(None, true, true, (0, 0)),
        BridgeListen::from((0, 0))
    );
    assert!(!BridgeListen::from((0, 0)).loopback_only);
}

#[test]
fn shells_ops_shares_the_watchers_open_shells_reader() {
    let dir = tempfile::tempdir().unwrap();
    let claude_dir = dir.path().join("claude");
    let data_dir = dir.path().join("notchling");
    let projects = claude_dir.join("projects/-work");
    std::fs::create_dir_all(&projects).unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    let transcript = projects.join(format!("{SESSION}.jsonl"));
    let transcript_str = transcript.to_string_lossy().into_owned();
    let output_path = dir
        .path()
        .join("b-old.output")
        .to_string_lossy()
        .into_owned();
    let call = json!({
        "type": "assistant",
        "timestamp": "2026-11-21T07:00:00.000Z",
        "message": {
            "role": "assistant",
            "content": [{
                "type": "tool_use",
                "id": "toolu_1",
                "name": "Bash",
                "input": {"command": "cargo watch", "run_in_background": true}
            }]
        }
    });
    let result = json!({
        "type": "user",
        "timestamp": "2026-11-21T07:00:01.000Z",
        "message": {
            "role": "user",
            "content": [{
                "type": "tool_result",
                "tool_use_id": "toolu_1",
                "is_error": false,
                "content": format!(
                    "Command running in background with ID: b-old. Output is being written to: {output_path}"
                )
            }]
        }
    });
    let pad_line = format!(
        r#"{{"type":"user","message":{{"role":"user","content":"{}"}}}}"#,
        "p".repeat(10_000)
    ) + "\n";
    let chunk: String = pad_line.repeat(100);
    std::fs::write(&transcript, format!("{call}\n{result}\n")).unwrap();

    let layout = Layout {
        claude_dir,
        data_dir: data_dir.clone(),
        socket: data_dir.join("notchling.sock"),
        socket_given: false,
        fixture: true,
    };
    let inbox = inbox_rig();
    let acting = Arc::new(Acting::in_memory(true));
    let watch_ops = Arc::new(ShellsOps::new(layout.roots()).with_seams(
        Arc::new(|_| HashMap::new()),
        Arc::new(|_, _| unreachable!()),
        Arc::new(|| 1_798_000_000.0),
        None,
    ));
    let candidates: Candidates = {
        let transcript = transcript_str.clone();
        Arc::new(move || {
            vec![Candidate {
                name: "Old".into(),
                transcript: transcript.clone(),
            }]
        })
    };
    let watch = ShellsWatch::new(watch_ops, inbox.ops.clone(), acting, candidates);
    watch.tick();
    use std::io::Write;
    for _ in 0..5 {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&transcript)
            .unwrap();
        f.write_all(chunk.as_bytes()).unwrap();
        drop(f);
        watch.tick();
    }
    assert!(!conversation::is_current(&transcript_str));

    let identity = Arc::new(Identifier::new(
        layout.roots(),
        Arc::new(SystemProcesses),
        Arc::new(Mutex::new(json!([]))),
        Arc::new(OnceLock::new()),
        Launches::default(),
    ));
    let ops = shells_ops(
        &layout,
        identity,
        watch.progress(),
        watch.open_shells_reader(),
    );
    let _bound = bind_identity(Some(verified(SESSION)));
    let mine = ops
        .call(&agent_caller(), ops::SHELLS_MINE, &json!({}))
        .unwrap();
    let rows = mine["shells"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], "b-old");
    inbox.ops.close();
}
