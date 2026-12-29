use super::kept::{Jobs, Kept, Source};
use super::*;
use crate::acting_ops::Room;
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
use notchling_local_api::topics;
use notchling_platform::watch::Batch;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::mpsc;
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(10);
const AT: i64 = 1_000_000;

fn codex_agent(id: &str) -> Agent {
    Agent {
        id: id.to_owned(),
        name: id.to_owned(),
        project: "app".to_owned(),
        cwd: "work".to_owned(),
        group: AgentGroup::Completed,
        label: "Idle".to_owned(),
        detail: None,
        since_ms: 1,
        target: AgentTarget::Resume {
            session_id: id.to_owned(),
            cwd: "work".to_owned(),
        },
        suggested_reply: None,
        transcript_path: None,
        host: "Codex".to_owned(),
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

struct CaptureRoom(Mutex<mpsc::Sender<[Value; 2]>>);

impl Room for CaptureRoom {
    fn publish(&self, topic: &str, event: &str, data: &Value) {
        self.publish_by_tier(topic, event, data, data);
    }

    fn publish_by_tier(&self, _topic: &str, event: &str, app: &Value, agents: &Value) {
        if event == topics::SESSIONS_OTHERS {
            let _ = lock(&self.0).send([app.clone(), agents.clone()]);
        }
    }

    fn can_answer(&self) -> bool {
        false
    }

    fn can_follow(&self, _topic: &str) -> bool {
        false
    }

    fn followed(&self, topic: &str) -> bool {
        topic == topics::SESSIONS_OTHERS
    }
}

#[test]
fn codex_account_record_is_read_once_per_list_and_per_change_event() {
    let dir = TempDir::new().unwrap();
    let jobs_dir = dir.path().join("jobs");
    let codex_dir = dir.path().join("codex");
    std::fs::create_dir_all(&jobs_dir).unwrap();
    std::fs::create_dir_all(&codex_dir).unwrap();
    let hidden: HashSet<String> = ["codex:d1", "codex:d2"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let rows = vec![
        codex_agent("codex:r1"),
        codex_agent("codex:r2"),
        codex_agent("codex:r3"),
        codex_agent("codex:r4"),
        codex_agent("codex:r5"),
        codex_agent("codex:d1"),
        codex_agent("codex:d2"),
    ];
    let every = EverySession::of(
        PathBuf::new(),
        Kept::new(
            Jobs {
                folder: jobs_dir,
                read: Box::new(move || hidden.clone()),
            },
            vec![Source {
                tool: CODEX,
                folders: vec![codex_dir],
                read: Box::new(move |_, _| Some(rows.clone())),
            }],
            SharedFailures::default(),
        ),
    );
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    every.attach_codex_account(Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        let pair = (
            "acct-0123456789abcdef".to_owned(),
            "a***@w***.com".to_owned(),
        );
        PinnedRows {
            revision: 7,
            accounts: HashMap::from([
                ("codex:r1".to_owned(), pair.clone()),
                ("codex:d1".to_owned(), pair),
            ]),
        }
    }));

    let values = every.values(AT);
    assert_eq!(values.len(), 5);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "values() must read the account record once"
    );

    calls.store(0, Ordering::SeqCst);
    let (tx, rx) = mpsc::channel();
    let clock = Arc::new(AtomicI64::new(AT));
    let now = clock.clone();
    let watch: Watch = Box::new(|_| {
        let (_send, recv) = mpsc::channel::<Batch>();
        Some((Box::new(()) as Box<dyn Send>, recv))
    });
    every.keep_watching(
        Arc::new(CaptureRoom(Mutex::new(tx))),
        Arc::new(move || now.load(Ordering::SeqCst)),
        watch,
    );
    let [event, agents] = rx.recv_timeout(WAIT).expect("sessions.others event");
    every.close();
    let text = agents.to_string();
    for hidden in ["acct-0123456789abcdef", "a***@w***.com", "\"account\""] {
        assert!(!text.contains(hidden), "{hidden} leaked in {text}");
    }
    for list in ["rows", "delegated"] {
        let told = agents[list].as_array().unwrap();
        assert_eq!(told.len(), event[list].as_array().unwrap().len());
        assert!(told.iter().all(|row| row["accountRevision"] == 7));
    }
    assert_eq!(event["rows"].as_array().unwrap().len(), 5);
    assert_eq!(event["delegated"].as_array().unwrap().len(), 2);
    let sent = event["rows"].as_array().unwrap().iter();
    assert!(sent.clone().all(|row| row["accountRevision"] == 7));
    assert_eq!(
        sent.filter(|row| row.get("account").is_some()).count(),
        1,
        "{event}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "sessions.others must read the account record once across rows and delegated"
    );
}
