use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn at(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

fn running_names(queue: &Queue) -> Vec<String> {
    queue
        .entries()
        .into_iter()
        .filter(|(_, p)| matches!(p, Place::Running { .. }))
        .map(|(e, _)| e.name)
        .collect()
}

#[test]
fn one_job_runs_and_the_rest_wait_in_order() {
    let mut queue = Queue::new(1);
    let a = queue.join("wt-a", "a", at(0)).unwrap();
    let b = queue.join("wt-b", "b", at(1)).unwrap();
    let c = queue.join("wt-c", "c", at(2)).unwrap();
    assert!(matches!(queue.place(a), Some(Place::Running { .. })));
    assert_eq!(
        queue.place(b),
        Some(Place::Waiting {
            ahead: 1,
            on: "a".into()
        })
    );
    assert_eq!(
        queue.place(c),
        Some(Place::Waiting {
            ahead: 2,
            on: "b".into()
        })
    );
    queue.leave(a, at(5));
    assert_eq!(running_names(&queue), ["b"]);
    assert_eq!(
        queue.place(c),
        Some(Place::Waiting {
            ahead: 1,
            on: "b".into()
        })
    );
    queue.leave(b, at(6));
    assert_eq!(running_names(&queue), ["c"]);
}

#[test]
fn several_jobs_run_at_once_when_the_limit_is_higher() {
    let mut queue = Queue::new(2);
    let a = queue.join("wt-a", "a", at(0)).unwrap();
    let b = queue.join("wt-b", "b", at(0)).unwrap();
    let c = queue.join("wt-c", "c", at(0)).unwrap();
    let d = queue.join("wt-d", "d", at(0)).unwrap();
    assert_eq!(running_names(&queue), ["a", "b"]);
    assert_eq!(
        queue.place(c),
        Some(Place::Waiting {
            ahead: 2,
            on: "a".into()
        })
    );
    queue.leave(b, at(3));
    assert_eq!(running_names(&queue), ["a", "c"]);
    assert!(matches!(queue.place(d), Some(Place::Waiting { .. })));
    queue.leave(a, at(4));
    assert_eq!(running_names(&queue), ["c", "d"]);
}

#[test]
fn raising_the_limit_starts_waiting_jobs_and_lowering_it_never_stops_one() {
    let mut queue = Queue::new(1);
    queue.join("wt-a", "a", at(0)).unwrap();
    queue.join("wt-b", "b", at(0)).unwrap();
    queue.join("wt-c", "c", at(0)).unwrap();
    queue.set_limit(3, at(1));
    assert_eq!(running_names(&queue), ["a", "b", "c"]);
    queue.set_limit(1, at(2));
    assert_eq!(running_names(&queue), ["a", "b", "c"]);
    assert_eq!(queue.limit(), 1);
    queue.set_limit(99, at(3));
    assert_eq!(queue.limit(), JOBS_RANGE.1);
}

#[test]
fn a_waiter_that_leaves_gives_up_its_place_and_the_line_closes_up() {
    let mut queue = Queue::new(1);
    let a = queue.join("wt-a", "a", at(0)).unwrap();
    let b = queue.join("wt-b", "b", at(1)).unwrap();
    let c = queue.join("wt-c", "c", at(2)).unwrap();
    assert!(queue.leave(b, at(3)));
    assert_eq!(queue.place(b), None);
    assert!(!queue.leave(b, at(3)));
    assert_eq!(
        queue.place(c),
        Some(Place::Waiting {
            ahead: 1,
            on: "a".into()
        })
    );
    queue.leave(a, at(4));
    assert_eq!(running_names(&queue), ["c"]);
}

#[test]
fn the_clock_of_a_job_starts_when_it_runs_not_when_it_joined() {
    let mut queue = Queue::new(1);
    let a = queue.join("wt-a", "a", at(0)).unwrap();
    let b = queue.join("wt-b", "b", at(1)).unwrap();
    assert_eq!(queue.ran_for(a, at(100)), Some(at(100)));
    assert_eq!(queue.ran_for(b, at(100)), None);
    queue.leave(a, at(100));
    assert_eq!(queue.ran_for(b, at(100)), Some(at(0)));
    assert_eq!(queue.ran_for(b, at(130)), Some(at(30)));
    assert_eq!(queue.place(b), Some(Place::Running { since: at(100) }));
}

#[test]
fn a_project_is_found_by_its_folder() {
    let mut queue = Queue::new(1);
    let a = queue.join("wt-a", "a", at(0)).unwrap();
    let b = queue.join("wt-b", "b", at(0)).unwrap();
    assert_eq!(queue.id_of("wt-a"), Some(a));
    assert_eq!(queue.id_of("wt-b"), Some(b));
    assert_eq!(queue.id_of("wt-c"), None);
}

#[test]
fn the_line_has_a_length_limit() {
    let mut queue = Queue::new(1);
    queue.join("wt-run", "run", at(0)).unwrap();
    for n in 0..MAX_WAITING {
        assert!(queue.join(&format!("wt-w{n}"), "w", at(0)).is_some());
    }
    assert!(queue.join("wt-late", "late", at(0)).is_none());
}

#[test]
fn only_steps_that_build_with_cargo_count() {
    let words = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
    assert!(heavy_step(&words("cargo test --workspace --locked")));
    assert!(heavy_step(&words("cargo +nightly clippy --all-targets")));
    assert!(heavy_step(&words("~/.cargo/bin/cargo nextest run")));
    assert!(heavy_step(&words("cargo-nextest nextest run")));
    assert!(heavy_step(&words("sh -c cargo fmt && cargo test")));
    assert!(heavy_step(&words("env CARGO_INCREMENTAL=0 cargo build")));
    assert!(!heavy_step(&words("cargo fmt --all --check")));
    assert!(!heavy_step(&words("cargo --version")));
    assert!(!heavy_step(&words("cargo deny check")));
    assert!(!heavy_step(&words("python3 -m guard lint")));
    assert!(!heavy_step(&words("tools/test-python.sh")));
    assert!(!heavy_step(&words("echo cargo")));
    assert!(!heavy_step(&words("grep -r cargoes src")));
}

#[test]
fn the_limit_is_kept_in_range() {
    assert_eq!(clamp_jobs(0), 1);
    assert_eq!(clamp_jobs(-5), 1);
    assert_eq!(clamp_jobs(2), 2);
    assert_eq!(clamp_jobs(40), 4);
}

fn one() -> usize {
    1
}

fn yes() -> bool {
    true
}

#[test]
fn a_second_run_waits_until_the_first_lets_go() {
    let lane = Arc::new(Lane::default());
    let first = lane.acquire("wt-a", "a", &one, &yes).unwrap();
    let got = Arc::new(AtomicBool::new(false));
    let waiter = {
        let (lane, got) = (lane.clone(), got.clone());
        std::thread::spawn(move || {
            let permit = lane.acquire("wt-b", "b", &one, &yes);
            got.store(permit.is_some(), Ordering::SeqCst);
        })
    };
    let waited_for = loop {
        if let Some(Place::Waiting { on, .. }) = lane.place_of("wt-b") {
            break on;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(waited_for, "a");
    assert!(!got.load(Ordering::SeqCst));
    let snapshot = lane.snapshot();
    assert_eq!(snapshot["limit"], 1);
    assert_eq!(snapshot["running"][0]["name"], "a");
    assert_eq!(snapshot["waiting"][0]["name"], "b");
    assert_eq!(snapshot["waiting"][0]["position"], 1);
    assert_eq!(snapshot["waiting"][0]["waitingFor"], "a");
    drop(first);
    waiter.join().unwrap();
    assert!(got.load(Ordering::SeqCst));
    assert_eq!(lane.place_of("wt-b"), None);
}

#[test]
fn a_waiter_whose_work_is_gone_leaves_the_line_without_running() {
    let lane = Arc::new(Lane::default());
    let first = lane.acquire("wt-a", "a", &one, &yes).unwrap();
    let wanted = Arc::new(AtomicBool::new(true));
    let waiter = {
        let (lane, wanted) = (lane.clone(), wanted.clone());
        std::thread::spawn(move || {
            lane.acquire("wt-b", "b", &one, &|| wanted.load(Ordering::SeqCst))
                .is_some()
        })
    };
    while lane.place_of("wt-b").is_none() {
        std::thread::sleep(Duration::from_millis(5));
    }
    wanted.store(false, Ordering::SeqCst);
    assert!(!waiter.join().unwrap());
    assert_eq!(lane.place_of("wt-b"), None);
    assert!(matches!(lane.place_of("wt-a"), Some(Place::Running { .. })));
    drop(first);
    assert_eq!(lane.place_of("wt-a"), None);
}

#[test]
fn a_raised_limit_lets_a_waiting_run_start_while_another_runs() {
    let lane = Arc::new(Lane::default());
    let jobs = Arc::new(std::sync::atomic::AtomicUsize::new(1));
    let reads = jobs.clone();
    let limit = move || reads.load(Ordering::SeqCst);
    let _first = lane.acquire("wt-a", "a", &limit, &yes).unwrap();
    let waiter = {
        let lane = lane.clone();
        let reads = jobs.clone();
        std::thread::spawn(move || {
            lane.acquire("wt-b", "b", &move || reads.load(Ordering::SeqCst), &yes)
                .is_some()
        })
    };
    while lane.place_of("wt-b").is_none() {
        std::thread::sleep(Duration::from_millis(5));
    }
    jobs.store(2, Ordering::SeqCst);
    assert!(waiter.join().unwrap());
}
