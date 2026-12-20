use super::{
    begin, fence_for, FakePlanSession, FenceDir, Opened, PlanError, PlanStart, FENCE_KEEP_MS,
};
use crate::bots_recipe::CancelToken;
use notchling_engine::bots::plan_fence::{BotFence, FENCE_DIR};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("nl-ps-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("project")).unwrap();
        Scratch(dir)
    }

    fn start(&self) -> PlanStart {
        PlanStart {
            run: "run-1".into(),
            item: "item-1".into(),
            folder: self.0.join("project"),
            model: "opus".into(),
            effort: "xhigh".into(),
            tools: ["Read", "Grep", "Glob", "Bash"].map(String::from).to_vec(),
            commands: ["git log", "rg", "notchling work report"]
                .map(String::from)
                .to_vec(),
            hook_command: "notchling hook".into(),
            expires_at: 9_000,
            write: false,
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn opened() -> Opened {
    Opened {
        job: "6ce4c19c".into(),
        session: "0f3a8c1e-2b4d-4e6f-8a9b-1c2d3e4f5a6b".into(),
        pid: Some(4242),
    }
}

type Order = Arc<Mutex<Vec<String>>>;

fn binder(order: &Order, accept: bool) -> impl Fn(&str, &str, Option<u32>) -> bool {
    let order = order.clone();
    move |session, tool, pid| {
        order
            .lock()
            .unwrap()
            .push(format!("bind {session} {tool} {pid:?}"));
        accept
    }
}

#[test]
fn the_session_is_bound_and_fenced_before_the_brief_is_sent() {
    let s = Scratch::new("order");
    let fences = FenceDir::new(&s.0);
    let port = FakePlanSession::new(vec![Ok(opened())]).watching(FenceDir::new(&s.0));
    let order: Order = Arc::default();
    let got = begin(
        &port,
        &fences,
        &binder(&order, true),
        &s.start(),
        "the brief",
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(got, opened());
    assert_eq!(port.events(), ["open", "send fence=true"]);
    assert_eq!(port.sent(), ["the brief"]);
    assert_eq!(
        order.lock().unwrap().clone(),
        ["bind 0f3a8c1e-2b4d-4e6f-8a9b-1c2d3e4f5a6b claude Some(4242)"]
    );
}

#[test]
fn the_fence_file_names_the_run_the_root_and_the_grant() {
    let s = Scratch::new("content");
    let fences = FenceDir::new(&s.0);
    let port = FakePlanSession::new(vec![Ok(opened())]);
    begin(
        &port,
        &fences,
        &binder(&Order::default(), true),
        &s.start(),
        "b",
        &CancelToken::new(),
    )
    .unwrap();
    let path = fences.path("run-1").unwrap();
    assert!(path.starts_with(s.0.join(FENCE_DIR)));
    let fence = BotFence::parse(&std::fs::read(path).unwrap()).unwrap();
    let root = std::fs::canonicalize(s.0.join("project")).unwrap();
    assert_eq!(fence.run, "run-1");
    assert_eq!(fence.root, root.to_string_lossy());
    assert_eq!(fence.expires, 9_000);
    assert_eq!(fence.tools, s.start().tools);
    assert_eq!(fence.commands, s.start().commands);
    assert_eq!(fence, fence_for(&s.start(), &opened(), &fence.root));
}

#[cfg(unix)]
#[test]
fn the_fence_folder_and_file_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let s = Scratch::new("private");
    let fences = FenceDir::new(&s.0);
    let port = FakePlanSession::new(vec![Ok(opened())]);
    begin(
        &port,
        &fences,
        &binder(&Order::default(), true),
        &s.start(),
        "b",
        &CancelToken::new(),
    )
    .unwrap();
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&s.0.join(FENCE_DIR)), 0o700);
    assert_eq!(mode(&fences.path("run-1").unwrap()), 0o600);
}

#[test]
fn a_bind_that_is_refused_stops_the_session_and_sends_nothing() {
    let s = Scratch::new("refused");
    let fences = FenceDir::new(&s.0);
    let port = FakePlanSession::new(vec![Ok(opened())]);
    let got = begin(
        &port,
        &fences,
        &binder(&Order::default(), false),
        &s.start(),
        "b",
        &CancelToken::new(),
    );
    assert_eq!(got, Err(PlanError::FAILED));
    assert_eq!(port.events(), ["open", "stop"]);
    assert!(port.sent().is_empty());
    assert!(!fences.exists("run-1"));
}

#[test]
fn a_fence_the_hook_could_not_read_back_stops_the_session() {
    let s = Scratch::new("badname");
    let fences = FenceDir::new(&s.0);
    let bad = Opened {
        session: "../x".into(),
        ..opened()
    };
    let port = FakePlanSession::new(vec![Ok(bad)]);
    let got = begin(
        &port,
        &fences,
        &binder(&Order::default(), true),
        &s.start(),
        "b",
        &CancelToken::new(),
    );
    assert_eq!(got, Err(PlanError::FAILED));
    assert_eq!(port.events(), ["open", "stop"]);
    assert!(port.sent().is_empty());
}

#[test]
fn a_session_that_will_not_open_binds_nothing() {
    let s = Scratch::new("noopen");
    let fences = FenceDir::new(&s.0);
    let port = FakePlanSession::new(vec![Err(PlanError::NoSession)]);
    let order: Order = Arc::default();
    let got = begin(
        &port,
        &fences,
        &binder(&order, true),
        &s.start(),
        "b",
        &CancelToken::new(),
    );
    assert_eq!(got, Err(PlanError::NoSession));
    assert!(order.lock().unwrap().is_empty());
    assert_eq!(port.events(), ["open"]);
}

#[test]
fn a_cancel_before_the_start_opens_nothing() {
    let s = Scratch::new("cancel-first");
    let cancel = CancelToken::new();
    cancel.cancel();
    let port = FakePlanSession::new(vec![Ok(opened())]);
    let got = begin(
        &port,
        &FenceDir::new(&s.0),
        &binder(&Order::default(), true),
        &s.start(),
        "b",
        &cancel,
    );
    assert_eq!(got, Err(PlanError::Cancelled));
    assert!(port.events().is_empty());
}

#[test]
fn a_cancel_after_the_fence_stops_the_session_before_the_brief() {
    let s = Scratch::new("cancel-late");
    let cancel = CancelToken::new();
    let port = FakePlanSession::new(vec![Ok(opened())]);
    let late = cancel.clone();
    let bind = move |_: &str, _: &str, _: Option<u32>| {
        late.cancel();
        true
    };
    let got = begin(&port, &FenceDir::new(&s.0), &bind, &s.start(), "b", &cancel);
    assert_eq!(got, Err(PlanError::Cancelled));
    assert_eq!(port.events(), ["open", "stop"]);
    assert!(port.sent().is_empty());
}

#[test]
fn a_brief_that_cannot_be_sent_stops_the_session() {
    let s = Scratch::new("nosend");
    let port =
        FakePlanSession::new(vec![Ok(opened())]).failing_send(vec![Err(PlanError::NoSession)]);
    let got = begin(
        &port,
        &FenceDir::new(&s.0),
        &binder(&Order::default(), true),
        &s.start(),
        "b",
        &CancelToken::new(),
    );
    assert_eq!(got, Err(PlanError::NoSession));
    assert_eq!(port.events(), ["open", "send fence=false", "stop"]);
}

#[test]
fn a_missing_project_folder_opens_nothing() {
    let s = Scratch::new("nofolder");
    let mut start = s.start();
    start.folder = s.0.join("gone");
    let port = FakePlanSession::new(vec![Ok(opened())]);
    let got = begin(
        &port,
        &FenceDir::new(&s.0),
        &binder(&Order::default(), true),
        &start,
        "b",
        &CancelToken::new(),
    );
    assert_eq!(got, Err(PlanError::FAILED));
    assert!(port.events().is_empty());
}

#[test]
fn a_second_write_replaces_the_fence() {
    let s = Scratch::new("replace");
    let fences = FenceDir::new(&s.0);
    let root = s.0.to_string_lossy();
    let mut fence = fence_for(&s.start(), &opened(), &root);
    fences.write(&fence).unwrap();
    fence.expires = 77;
    fences.write(&fence).unwrap();
    let back = BotFence::parse(&std::fs::read(fences.path(&fence.run).unwrap()).unwrap());
    assert_eq!(back.unwrap().expires, 77);
}

#[test]
fn the_sweep_removes_fences_long_expired_and_keeps_the_rest() {
    let s = Scratch::new("sweep");
    let fences = FenceDir::new(&s.0);
    let root = s.0.to_string_lossy();
    let mut old = fence_for(&s.start(), &opened(), &root);
    old.expires = 1_000;
    let mut fresh = fence_for(&s.start(), &opened(), &root);
    fresh.run = "fresh-1".into();
    fresh.expires = 1_000 + FENCE_KEEP_MS;
    fences.write(&old).unwrap();
    fences.write(&fresh).unwrap();
    let now = 1_000 + FENCE_KEEP_MS;
    assert_eq!(fences.sweep(now, &|_| false), 1);
    assert!(!fences.exists(&old.run));
    assert!(fences.exists("fresh-1"));
    assert_eq!(fences.sweep(now, &|_| false), 0);
}

#[test]
fn the_sweep_keeps_the_fence_of_a_run_that_is_still_live() {
    let s = Scratch::new("sweep-live");
    let fences = FenceDir::new(&s.0);
    let root = s.0.to_string_lossy();
    let mut old = fence_for(&s.start(), &opened(), &root);
    old.expires = 1_000;
    fences.write(&old).unwrap();
    let now = 1_000 + FENCE_KEEP_MS * 3;
    assert_eq!(fences.sweep(now, &|run| run == "run-1"), 0);
    assert!(fences.exists("run-1"));
    assert_eq!(fences.sweep(now, &|_| false), 1);
    assert!(!fences.exists("run-1"));
}

#[test]
fn the_sweep_leaves_a_file_it_cannot_read_as_a_fence_when_it_is_new() {
    let s = Scratch::new("sweep-junk");
    let fences = FenceDir::new(&s.0);
    std::fs::create_dir_all(s.0.join(FENCE_DIR)).unwrap();
    std::fs::write(s.0.join(FENCE_DIR).join("junk.json"), b"x").unwrap();
    assert_eq!(fences.sweep(i64::MAX, &|_| false), 0);
    assert!(s.0.join(FENCE_DIR).join("junk.json").exists());
}

#[test]
fn the_sweep_of_a_missing_folder_is_zero() {
    let s = Scratch::new("sweep-none");
    assert_eq!(FenceDir::new(&s.0).sweep(1, &|_| false), 0);
}
