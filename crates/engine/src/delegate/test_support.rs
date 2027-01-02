use super::deps::Deps;
use super::options::{Options, Tool};
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use crate::tools::acp::Spawner as AcpSpawner;
use crate::tools::codex::fake::FakeSpawner as CodexFake;
use crate::tools::codex::plan::TurnSpec;
use crate::tools::codex::process::{RealSpawner, SpawnError, ToolProcess, ToolSpawner};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub fn scratch(tag: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = crate::test_tmp::sweep_at_exit(std::env::temp_dir().join(format!(
        "nl-delegate-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    )));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch folder");
    dir
}

pub struct Rig {
    pub deps: Deps,
    pub codex: Arc<CodexFake>,
    pub agy: Arc<AcpFake>,
    pub claude: Arc<CodexFake>,
    pub folder: PathBuf,
    pub root: PathBuf,
}

impl Rig {
    pub fn codex_media(&self) -> PathBuf {
        self.deps.codex_media_root.clone()
    }

    pub fn agy_media(&self) -> PathBuf {
        self.deps.agy_media_root.clone()
    }

    pub fn options(&self, tool: Tool, prompt: &str) -> Options {
        Options {
            tool,
            prompt: prompt.into(),
            model: None,
            effort: None,
            folder: self.folder.to_string_lossy().into_owned(),
            out: None,
            write: false,
            map: false,
            session: None,
            timeout: Duration::from_secs(30),
            commands: Vec::new(),
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub fn rig(agy: AcpFake) -> Rig {
    let root = scratch("rig");
    let folder = root.join("work");
    std::fs::create_dir_all(&folder).expect("work folder");
    let codex = Arc::new(CodexFake::new());
    let agy = Arc::new(agy);
    let claude = Arc::new(CodexFake::new());
    let deps = Deps {
        claude_binary: Some(PathBuf::from("/fake/claude")),
        claude: claude.clone(),
        claude_target: None,
        claude_done: None,
        claude_started: None,
        codex_binary: Some(PathBuf::from("/fake/codex")),
        codex: codex.clone(),
        codex_home: root.join("codex-home"),
        codex_media_root: root.join("codex-home/generated_images"),
        path: "/fake/bin".into(),
        network: true,
        continue_after_network: true,
        network_waits: &[Duration::ZERO; 3],
        heard: None,
        catalog_file: Some(root.join("catalog.json")),
        notchling_binary: PathBuf::from("/fake/notchling"),
        agy_binary: Some("/fake/agy".into()),
        agy: agy.clone() as Arc<dyn AcpSpawner>,
        agy_media_root: root.join("agy/brain"),
        agy_home: None,
        agy_reading: None,
        outcome_seen: None,
        capture: Arc::new(|_, _| None),
        depth: 1,
        stop: Arc::new(AtomicBool::new(false)),
        agy_trust: None,
        recorder: None,
        cancel_grace: Duration::from_millis(100),
        terminate_after: Duration::from_millis(200),
        quota: None,
        quota_switch: None,
        pool: None,
        plans: None,
        meter: None,
        reply_limits: true,
        confine: false,
        clean: false,
        end_checks: None,
        review_loop: None,
        escalated: None,
        seat_shell: PathBuf::from(super::seat_supervisor::SHELL),
        tools_off: false,
        new_choice: false,
        caller_tool: None,
        asked: super::role_models::Asked::default(),
        turn: None,
        until: None,
    };
    Rig {
        deps,
        codex,
        agy,
        claude,
        folder,
        root,
    }
}

pub struct ShScript {
    pub script: String,
}

impl ToolSpawner for ShScript {
    fn spawn(&self, spec: &TurnSpec) -> Result<Arc<dyn ToolProcess>, SpawnError> {
        RealSpawner.spawn(&TurnSpec {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), self.script.clone()],
            cwd: spec.cwd.clone(),
            env: spec
                .env
                .iter()
                .filter(|(k, _)| k != "PATH")
                .cloned()
                .chain([("PATH".to_string(), Some("/usr/bin:/bin".to_string()))])
                .collect(),
            own_group: spec.own_group,
            stdin: spec.stdin.clone(),
            keep_fd: spec.keep_fd,
        })
    }
}

pub fn same_as_golden(folder: &str, name: &str, now: &str) {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(folder)
        .join(format!("{name}.txt"));
    if !file.exists() {
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("golden folder");
        std::fs::write(&file, now).expect("golden file");
        panic!("{name} was missing and is written now: read it, then run again");
    }
    let kept = std::fs::read_to_string(&file).expect("golden file");
    assert_eq!(kept, now, "{name}");
}
