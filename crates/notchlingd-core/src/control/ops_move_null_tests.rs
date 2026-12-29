use crate::acting_ops_tests::{app, sessions, setup_in, PROMPT};
use crate::late_emit::Events;
use notchling_engine::control::{FakeLauncher, LaunchOutput, Launcher};
use notchling_engine::sessions::Roots;
use notchling_events::kinds::agents::ControlAction;
use notchling_events::{MemorySink, Salt};
use notchling_local_api::ops;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn null_tool_and_account_still_move_a_claude_session_and_record_audit_event() {
    let dir = std::env::temp_dir().join(format!("nl-ctl-null-move-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let lane_b = dir.join("lanes").join("b");
    std::fs::create_dir_all(&lane_b).unwrap();
    let lane_path = lane_b.display().to_string();
    std::fs::write(
        dir.join("lanes.json"),
        json!([{
            "name": "b",
            "path": lane_path,
            "accountID": "acc-b",
            "email": "b@example.com"
        }])
        .to_string(),
    )
    .unwrap();
    let roots = Roots {
        main_dir: dir.join("claude"),
        lanes_file: dir.join("lanes.json"),
    };
    let _guard = Dir(dir);

    for (name, extra) in [
        ("tool-null", json!({"tool": null})),
        ("account-null", json!({"account": null})),
        ("both-null", json!({"tool": null, "account": null})),
    ] {
        let fake = Arc::new(FakeLauncher::new());
        fake.push_output(Ok(LaunchOutput::ok("")));
        fake.push_output(Ok(LaunchOutput::ok("backgrounded · 9f8e7d6c (idle)\n")));
        let sink = Arc::new(MemorySink::new());
        let events = Events::new(sink.clone(), Arc::new(Salt([5u8; 32]).into()));
        let launcher: Arc<dyn Launcher> = fake.clone();
        let s = setup_in(true, PROMPT, sessions(), roots.clone(), Some(launcher));
        let ops = s.ops.with_events(events);
        let mut args = json!({"id": "job-a", "to_config_dir": lane_path});
        for (k, v) in extra.as_object().unwrap() {
            args.as_object_mut().unwrap().insert(k.clone(), v.clone());
        }
        let reply = ops.call(&app(), ops::SESSION_MOVE, &args).expect(name);
        assert_eq!(reply, json!({"jobId": "9f8e7d6c"}), "{name}");
        assert_eq!(fake.commands().len(), 2, "{name}");
        let logged = format!("{:?}", sink.events());
        assert!(
            logged.contains(&format!("{:?}", ControlAction::Move)) || logged.contains("move"),
            "{name}: {logged}"
        );
    }
}
