use super::{confined_deps, fenced_start, WriterRun};
use crate::bots_plan_session::{begin, FakePlanSession, FenceDir, Opened};
use crate::bots_recipe::CancelToken;
use notchling_engine::delegate::real::{self, Folders};
use notchling_work::bots::plan_fence::{decide, BotFence, Verdict};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-bw-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("tree/src")).unwrap();
    std::fs::write(dir.join("tree/src/a.rs"), "x").unwrap();
    std::fs::canonicalize(dir).unwrap()
}

#[test]
fn writer_start_lists_the_write_tools_and_only_the_work_commands() {
    let dir = temp("start");
    let tree = dir.join("tree");
    let start = fenced_start(&WriterRun {
        run: "run-9",
        item: "w-1",
        folder: &tree,
        model: "sonnet",
        effort: "high",
        hook_command: "notchling hook",
        expires_at: 5_000,
    });
    assert!(start.write);
    assert_eq!(
        start.tools,
        ["Read", "Grep", "Glob", "Edit", "Write", "Bash"]
    );
    assert_eq!(
        start.commands,
        [
            "notchling work task",
            "notchling work note",
            "notchling work report"
        ]
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn writer_fence_file_carries_write_rules_through_the_hook() {
    let dir = temp("fence");
    let tree = dir.join("tree");
    let start = fenced_start(&WriterRun {
        run: "run-9",
        item: "w-1",
        folder: &tree,
        model: "sonnet",
        effort: "high",
        hook_command: "notchling hook",
        expires_at: 5_000,
    });
    let fences = FenceDir::new(&dir);
    let port = FakePlanSession::new(vec![Ok(Opened {
        job: "j".into(),
        session: "s-1".into(),
        pid: None,
    })]);
    begin(
        &port,
        &fences,
        &|_, _, _| true,
        &start,
        "brief",
        &CancelToken::new(),
    )
    .unwrap();
    let fence = BotFence::parse(&std::fs::read(fences.path("run-9").unwrap()).unwrap()).unwrap();
    assert!(fence.write);
    let resolve = |p: &Path| std::fs::canonicalize(p).ok();
    let edit = |path: &str| {
        let event = json!({"tool_name": "Edit", "tool_input": {"file_path": path}});
        decide(&fence, &event, 1, &resolve)
    };
    assert_eq!(edit("src/a.rs"), Verdict::Allow);
    assert!(matches!(edit(".github/workflows/x.yml"), Verdict::Deny(_)));
    assert!(matches!(edit("/etc/passwd"), Verdict::Deny(_)));
    let gone = dir.join("nothing");
    assert!(
        BotFence::parse(&std::fs::read(gone).unwrap_or_default()).is_none(),
        "no fence file means the hook denies"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn writer_deps_confine_agy_and_keep_tools_on() {
    let root = temp("deps");
    let folders = Folders {
        home: root.join("home"),
        codex_home: root.join("codex"),
        antigravity: root.join("agy"),
        claude_json: root.join("claude.json"),
        path: String::new(),
        network: false,
        continue_after_network: true,
        catalog_file: root.join("catalog.json"),
        quota_dir: None,
    };
    let mut deps = real::deps(&folders, Arc::new(AtomicBool::new(false)));
    assert!(!deps.confine && deps.reply_limits);
    deps.tools_off = true;
    let deps = confined_deps(deps);
    assert!(deps.confine && !deps.tools_off && !deps.reply_limits);
    let _ = std::fs::remove_dir_all(root);
}
