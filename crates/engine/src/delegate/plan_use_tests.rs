use super::*;
use crate::delegate::command::{run_with, Context, RecordTo};
use crate::delegate::outcome::Outcome;
use crate::delegate::pool::PoolAccount;
use crate::delegate::record::{self, Delegation, Recorder};
use crate::delegate::test_support::{rig, Rig};
use crate::delegate::watchdog::Watch;
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use crate::tools::codex::fake::{FakeRun, FakeSpawner as CodexFake};

struct Rising {
    ran: Arc<CodexFake>,
    active: bool,
}

impl Pool for Rising {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
        let more = if self.ran.specs().is_empty() {
            0.0
        } else {
            4.0
        };
        let seat = PoolAccount {
            id: "work".into(),
            label: "work@example.com".into(),
            active: self.active,
            reachable: true,
            session: Some(10.0 + more),
            week: Some(20.0 + more / 4.0),
            ..PoolAccount::default()
        };
        (tool == Tool::Codex).then_some(seat).into_iter().collect()
    }
}

fn ready(active: bool) -> Rig {
    let mut rig = rig(AcpFake::new());
    rig.codex.push(FakeRun::ok(&[
        r#"{"type":"thread.started","thread_id":"019e-s1"}"#,
        r#"{"type":"item.completed","item":{"id":"i1","type":"agent_message","text":"Read."}}"#,
        r#"{"type":"turn.completed","usage":{"input_tokens":1,"output_tokens":1}}"#,
    ]));
    rig.deps.pool = Some(Arc::new(Rising {
        ran: rig.codex.clone(),
        active,
    }));
    rig
}

fn run(rig: &Rig, more: &[&str]) -> Delegation {
    let dir = rig.root.join("data/delegations");
    let ctx = Context {
        cwd: &rig.folder,
        home: Some(&rig.root),
        depth: None,
        record: Some(RecordTo {
            dir: &dir,
            parent_session: "parent-1",
            parent_cwd: "/work/app",
            pid: std::process::id(),
        }),
    };
    let watch = Watch {
        tick: Duration::from_millis(10),
        ..Watch::real(None)
    };
    let mut args: Vec<String> = vec!["codex".into(), "--timeout".into(), "60".into()];
    args.extend(more.iter().map(|arg| arg.to_string()));
    args.extend(["--".to_string(), "read this".to_string()]);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    run_with(&args, &ctx, rig.deps.clone(), &watch, &mut out, &mut err);
    let mut records = record::read_all(&dir);
    assert_eq!(records.len(), 1, "{}", String::from_utf8_lossy(&err));
    records.remove(0)
}

#[test]
fn a_finished_job_keeps_what_its_plan_had_used_before_and_after() {
    for new_choice in [false, true] {
        let mut rig = ready(true);
        rig.deps.new_choice = new_choice;
        let job = run(&rig, &[]);
        let (start, end) = (job.use_at_start.unwrap(), job.use_at_end.unwrap());
        assert_eq!((start.session, start.week), (Some(10.0), Some(20.0)));
        assert_eq!((end.session, end.week), (Some(14.0), Some(21.0)));
        assert_eq!(start.account, "work");
        assert!(!start.chat, "the person chats in another tool");
    }
}

#[test]
fn a_plan_the_person_chats_on_is_marked() {
    let mut rig = ready(true);
    rig.deps.caller_tool = Some(Tool::Codex);
    let job = run(&rig, &[]);
    assert!(job.use_at_start.unwrap().chat);
    assert!(job.use_at_end.unwrap().chat);
}

#[test]
fn a_job_without_readings_is_logged_as_before() {
    let mut rig = ready(false);
    let job = run(&rig, &[]);
    assert_eq!((job.use_at_start, job.use_at_end), (None, None));
    rig = ready(true);
    rig.deps.pool = None;
    let job = run(&rig, &[]);
    let text = serde_json::to_string(&job).unwrap();
    assert!(!text.contains("useAt"), "{text}");
    assert!(!text.contains("image"), "{text}");
    let old: Delegation = serde_json::from_str(&text).unwrap();
    assert_eq!(old, job);
}

#[test]
fn a_job_that_makes_an_image_is_logged_as_one() {
    let rig = ready(true);
    let made = |write: bool, out: Option<&str>, media: &[&str]| {
        let dir = rig
            .root
            .join(format!("log-{write}-{out:?}-{}", media.len()));
        let mut options = rig.options(Tool::Codex, "draw");
        options.write = write;
        options.out = out.map(String::from);
        let record = Delegation::new("parent", "", &options, 1.0, std::process::id());
        let recorder = Recorder::start(&dir, record, 1.0);
        let mut outcome = Outcome::new(Tool::Codex);
        outcome.media = media.iter().map(|file| file.to_string()).collect();
        recorder.finish(&outcome, false, 2.0);
        record::read_all(&dir)[0].image
    };
    assert!(made(false, Some("pictures"), &[]));
    assert!(made(false, None, &["a.png"]));
    assert!(!made(true, None, &["a.png"]));
    assert!(!made(false, None, &[]));
}
