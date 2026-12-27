use super::*;
use crate::sessions::agent::{sample, AgentTarget, NodeRef};
use crate::sessions::testutil::TempDir;
use serde_json::json;
use std::cell::RefCell;

const JOB: &str = "be50d36a";
const PID: u32 = 4_242;
const OURS: Process = Process::Ours {
    started_ms: None,
    ticks: None,
};

struct World {
    dir: TempDir,
    roots: Roots,
    asked: RefCell<Vec<u32>>,
}

fn world(tag: &str) -> World {
    let dir = TempDir::new(tag);
    let roots = Roots {
        main_dir: dir.path("claude"),
        lanes_file: dir.path("lanes.json"),
    };
    World {
        dir,
        roots,
        asked: RefCell::default(),
    }
}

impl World {
    fn job(&self, id: &str, state: &str) -> Agent {
        let record = json!({
            "state": state, "sessionId": format!("row-{id}"), "resumeSessionId": "resumed",
            "linkScanPath": "/w/projects/file.jsonl"
        });
        let path = format!("claude/jobs/{id}/state.json");
        self.dir.write(&path, &record.to_string());
        let mut agent = sample(AgentTarget::Job(id.into()), None);
        agent.id = format!("row-{id}");
        agent
    }

    fn open(&self, session: &Value) {
        let mut session = session.clone();
        session["pid"] = json!(PID);
        self.dir
            .write("claude/sessions/4242.json", &session.to_string());
    }

    fn over(&self, agents: &[Agent]) -> Vec<Option<Over>> {
        let process = |pid: u32| {
            self.asked.borrow_mut().push(pid);
            OURS
        };
        let look = Look {
            process: &process,
            settled: &|_| false,
        };
        jobs_over(&self.roots, &look, agents)
    }

    fn one(&self, agent: &Agent) -> Option<Over> {
        self.over(std::slice::from_ref(agent)).remove(0)
    }
}

#[test]
fn a_job_is_not_over_while_its_conversation_is_open_anywhere() {
    let w = world("over-open");
    let mut agent = w.job(JOB, "done");
    agent.transcript_path = Some("/w/projects/older.jsonl".into());
    assert_eq!(w.one(&agent), Some(Over::Done));
    for open in [
        json!({"sessionId": "row-be50d36a"}),
        json!({"sessionId": "resumed"}),
        json!({"sessionId": "file"}),
        json!({"sessionId": "older"}),
        json!({"sessionId": "x", "jobId": JOB}),
        json!({"sessionId": "x", "parkedJobId": JOB}),
    ] {
        w.open(&open);
        assert_eq!(w.one(&agent), Some(Over::Runs), "{open}");
    }
    w.open(&json!({"sessionId": "x", "jobId": "other"}));
    assert_eq!(w.one(&agent), Some(Over::Done), "somebody else's");
}

#[test]
fn only_a_record_that_says_it_ended_is_over() {
    let w = world("over-states");
    for (state, over) in [
        ("stopped", Over::Stopped),
        ("done", Over::Done),
        ("working", Over::Unsure),
        ("blocked", Over::Unsure),
        ("failed", Over::Unsure),
    ] {
        assert_eq!(w.one(&w.job(JOB, state)), Some(over), "{state}");
    }
    let agent = w.job(JOB, "done");
    w.dir.write("claude/jobs/be50d36a/state.json", "{ half");
    assert_eq!(w.one(&agent), Some(Over::Unsure), "its own torn record");
}

#[test]
fn one_session_file_that_cannot_be_read_leaves_every_job_on_offer() {
    let w = world("over-unread");
    let rows = [w.job("done0001", "done"), w.job("stop0001", "stopped")];
    w.dir.write("claude/sessions/4242.json", "{ half a wri");
    for over in w.over(&rows) {
        let over = over.unwrap();
        assert_eq!(over, Over::Unread);
        assert!(over.offered() && !over.ended());
    }
    assert!(!Over::Unsure.offered() && !Over::Runs.offered());
}

#[test]
fn a_shell_job_a_headless_one_and_one_on_another_machine_are_never_restarted() {
    let w = world("over-kinds");
    let agent = w.job(JOB, "done");
    let shell = Agent {
        command: Some("npm test".into()),
        ..agent.clone()
    };
    let headless = Agent {
        headless: true,
        ..agent.clone()
    };
    let remote = Agent {
        node: Some(NodeRef {
            id: "0123456789abcdef".into(),
            name: "w1".into(),
            online: true,
        }),
        ..agent
    };
    assert_eq!(w.over(&[shell, headless, remote]), [None, None, None]);
    assert!(w.asked.borrow().is_empty());
}

#[test]
fn a_list_of_jobs_reads_the_session_files_once() {
    let w = world("over-once");
    let rows = ["done0001", "done0002", "done0003"].map(|id| w.job(id, "done"));
    w.open(&json!({"sessionId": "x", "jobId": "done0002"}));
    assert_eq!(
        w.over(&rows),
        [Some(Over::Done), Some(Over::Runs), Some(Over::Done)]
    );
    assert_eq!(*w.asked.borrow(), [PID]);
}
