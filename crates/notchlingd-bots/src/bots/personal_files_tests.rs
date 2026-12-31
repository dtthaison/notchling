use super::*;
use crate::bots_personal_ops::tests::{app, held, installed, ops_on, root, Jobs, Root};
use crate::bots_reach::marks_tests::{answer, OldMachine};
use crate::op_group::OpGroup;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_work::bots::personal::brain::Choice;
use notchling_work::bots::personal::turns::{BrainEvent, BrainRun, Spawner, TurnRequest};
use std::sync::{Arc, Mutex};

const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x08\0\0\0\x08\x08\x06\0\0\0";

struct Shown {
    tool: String,
    prompt: String,
    marks: RunMarks,
    files: Vec<(String, Vec<u8>)>,
}

#[derive(Default)]
struct Looking {
    runs: Mutex<Vec<Shown>>,
    first: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

struct Said(std::vec::IntoIter<BrainEvent>);

impl BrainRun for Said {
    fn next(&mut self) -> Option<BrainEvent> {
        self.0.next()
    }
}

fn files_in(dir: &std::path::Path, root: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_in(&path, root));
        } else {
            let name = path.strip_prefix(root).expect("inside");
            let bytes = std::fs::read(&path).expect("read");
            found.push((name.display().to_string(), bytes));
        }
    }
    found
}

impl Spawner for Looking {
    fn start(&self, req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        let late = self.first.lock().expect("first").take();
        if let Some(job) = late {
            job();
        }
        self.runs.lock().expect("runs").push(Shown {
            tool: req.pick.map(|p| p.tool.clone()).unwrap_or_default(),
            prompt: req.prompt.to_string(),
            marks: req.guard.marks,
            files: files_in(&req.home.join("given"), req.home),
        });
        Ok(Box::new(Said(answer().into_iter())))
    }
}

struct Rig {
    root: Root,
    jobs: Jobs,
    ops: Arc<PersonalOps>,
    seen: Arc<Looking>,
}

fn rig(tools: &[&str]) -> Rig {
    let root = root();
    let (spawn, jobs) = held();
    let ops = installed(&root.0, spawn);
    let seen: Arc<Looking> = Arc::default();
    ops.bind_spawner(seen.clone());
    let picks: Vec<Choice> = tools
        .iter()
        .map(|tool| Choice {
            tool: tool.to_string(),
            account: "work".into(),
            model: "m".into(),
            effort: "high".into(),
            window: None,
        })
        .collect();
    ops.bind_pool(Arc::new(move |_: &str, _: i64| {
        Ok((picks.clone(), Vec::new()))
    }));
    Rig {
        root,
        jobs,
        ops,
        seen,
    }
}

impl Rig {
    fn home(&self) -> BotHome {
        BotHome::new(&self.root.0, PERSONAL_ID, "assistant").expect("home")
    }

    fn put(&self, extra: &[u8], private: bool) -> (String, Vec<u8>) {
        let bytes = [PICTURE, extra].concat();
        let path = self.root.0.join("picture.png");
        std::fs::write(&path, &bytes).expect("write");
        let args = json!({"bot": "assistant", "path": path, "private": private});
        let put = self.ops.call(&app(), ops::BOTS_MEDIA_PUT, &args);
        let id = put.expect("put")["item"]["id"].as_str().map(String::from);
        (id.expect("id"), bytes)
    }

    fn say(&self, media: &[&str]) -> Value {
        let args = json!({"bot": "assistant", "text": "Look", "media": media, "wait": true});
        let said = self.ops.call(&app(), ops::BOTS_SAY, &args).expect("say");
        said["turn"].clone()
    }

    fn shown(&self) -> Shown {
        self.seen.runs.lock().expect("runs").remove(0)
    }

    fn left(&self) -> usize {
        files_in(&self.home().root().join("given"), self.home().root()).len()
    }
}

#[test]
fn a_run_sees_the_pictures_of_its_own_message_and_no_others() {
    let r = rig(&["claude"]);
    let (one, first) = r.put(b"one", false);
    let (two, second) = r.put(b"two", false);
    for (id, bytes) in [(&one, first), (&two, second)] {
        let turn = r.say(&[id]);
        assert_eq!(turn["state"], "answered", "{turn}");
        let shown = r.shown();
        let turn = turn["id"].as_str().expect("id");
        let path = format!("given/{turn}/{id}.png");
        assert!(shown.prompt.contains(&path), "{}", shown.prompt);
        assert_eq!(shown.files, [(path, bytes)]);
        assert!(shown.marks.is_clean());
        assert_eq!(r.left(), 0, "gone after the answer");
    }
    r.say(&[]);
    let shown = r.shown();
    assert!(shown.files.is_empty() && !shown.prompt.contains("given/"));
}

#[test]
fn a_late_job_of_a_stopped_turn_leaves_the_next_turns_picture_alone() {
    let r = rig(&["claude"]);
    let (id, bytes) = r.put(b"one", false);
    let args = json!({"bot": "assistant", "text": "Wait"});
    r.ops.call(&app(), ops::BOTS_SAY, &args).expect("say");
    let stop = json!({"bot": "assistant"});
    r.ops
        .call(&app(), ops::BOTS_PERSONAL_STOP, &stop)
        .expect("stop");
    let late = r.jobs.lock().expect("jobs").remove(0);
    *r.seen.first.lock().expect("first") = Some(late);
    let turn = r.say(&[&id]);
    let turn = turn["id"].as_str().expect("id");
    let path = format!("given/{turn}/{id}.png");
    assert_eq!(r.shown().files, [(path, bytes)]);
    assert_eq!(r.left(), 0);
}

#[test]
fn a_private_picture_marks_the_chat_and_goes_only_to_a_tool_with_a_gate() {
    let r = rig(&["codex", "claude"]);
    let (open, _) = r.put(b"open", false);
    let (own, _) = r.put(b"own", true);
    r.say(&[&open]);
    assert_eq!(r.shown().tool, "codex");
    r.say(&[&own]);
    let shown = r.shown();
    assert_eq!((shown.tool.as_str(), shown.files.len()), ("claude", 1));
    assert!(shown.marks.private);
    r.say(&[]);
    let shown = r.shown();
    assert_eq!(shown.tool, "claude", "the chat stays private");
    assert!(shown.marks.private);
}

#[test]
fn a_bot_without_a_gate_is_not_shown_a_private_picture() {
    let r = rig(&["codex"]);
    let (own, _) = r.put(b"own", true);
    let turn = r.say(&[&own]);
    assert_eq!(turn["reason"], "guard_no_tool", "{turn}");
    assert!(r.seen.runs.lock().expect("runs").is_empty());
    assert_eq!(r.left(), 0);
}

#[test]
fn a_picture_that_can_not_be_read_ends_the_turn_and_starts_nothing() {
    let r = rig(&["claude"]);
    let (id, _) = r.put(b"one", false);
    let blobs = r.home().root().join("media").join("blobs");
    std::fs::remove_dir_all(blobs).expect("lose the file");
    let turn = r.say(&[&id]);
    assert_eq!(turn["state"], "failed", "{turn}");
    assert!(r.seen.runs.lock().expect("runs").is_empty());
    assert_eq!(r.say(&[])["state"], "answered", "the next one runs");
}

#[test]
fn files_a_crash_left_are_gone_after_a_start() {
    let r = rig(&["claude"]);
    let left = r.home().root().join("given").join("t0");
    std::fs::create_dir_all(&left).expect("dir");
    std::fs::write(left.join("m1.png"), PICTURE).expect("left");
    ops_on(&r.root.0, true, held().0)
        .reconcile()
        .expect("start");
    assert_eq!(r.left(), 0);
}

#[test]
fn a_member_machine_gets_the_picture_with_the_run() {
    let r = rig(&["claude"]);
    let (id, bytes) = r.put(b"one", false);
    let far = OldMachine::new(answer());
    let reach =
        crate::bots_personal_ops::tests::reach_tests::OldReach(far.clone(), r.root.0.clone());
    r.ops.bind_reach(Arc::new(reach));
    let pin = json!({"bot": "assistant", "node": "m1"});
    r.ops.call(&app(), ops::BOTS_PIN, &pin).expect("pin");
    let turn = r.say(&[&id]);
    assert_eq!(turn["state"], "answered", "{turn}");
    let starts = far.starts.lock().expect("starts");
    let path = format!("given/{}/{id}.png", turn["id"].as_str().expect("id"));
    let files = starts[0]["files"].as_array().expect("files");
    let file = files.iter().find(|f| f["path"] == path).expect("the file");
    let data = notchling_work::bots::personal::media::to_base64(&bytes);
    assert_eq!(file["data"], data);
    assert!(starts[0]["prompt"].to_string().contains(&path));
}
