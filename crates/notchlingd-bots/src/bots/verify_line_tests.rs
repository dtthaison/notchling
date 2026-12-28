use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);

fn key(number: u64) -> Key {
    ("octo/hello".into(), number)
}

fn threads() -> Spawn {
    Arc::new(|job| {
        std::thread::spawn(job);
    })
}

#[test]
fn two_run_at_a_time_for_each_project_and_every_job_gets_its_turn() {
    let line = Line::new(threads());
    let (started, seen) = mpsc::channel();
    let (go, gate) = mpsc::channel::<()>();
    let gate = Arc::new(Mutex::new(gate));
    let running = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    for n in 0..6 {
        let (started, gate) = (started.clone(), gate.clone());
        let (running, most) = (running.clone(), most.clone());
        let job = move || {
            most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            started.send(n).unwrap();
            let open = lock(&gate).recv_timeout(WAIT);
            running.fetch_sub(1, Ordering::SeqCst);
            open.unwrap();
        };
        line.add("a", key(n), false, Box::new(job));
    }
    let mut order: Vec<u64> = (0..2).map(|_| seen.recv_timeout(WAIT).unwrap()).collect();
    let (other, elsewhere) = mpsc::channel();
    line.add(
        "b",
        key(9),
        false,
        Box::new(move || other.send(()).unwrap()),
    );
    elsewhere.recv_timeout(WAIT).unwrap();
    assert!(seen.try_recv().is_err());
    for _ in 0..6 {
        go.send(()).unwrap();
    }
    order.extend((2..6).map(|_| seen.recv_timeout(WAIT).unwrap()));
    order.sort();
    assert_eq!(order, [0, 1, 2, 3, 4, 5]);
    assert_eq!(most.load(Ordering::SeqCst), AT_ONCE);
}

fn held() -> (Line, Arc<Mutex<Vec<Job>>>) {
    let jobs: Arc<Mutex<Vec<Job>>> = Arc::default();
    let queue = jobs.clone();
    (Line::new(Arc::new(move |job| lock(&queue).push(job))), jobs)
}

#[test]
fn a_job_that_panics_keeps_no_seat() {
    let (line, workers) = held();
    let ran = Arc::new(AtomicUsize::new(0));
    line.add("a", key(9), false, Box::new(|| panic!("a job that fails")));
    for n in 0..3 {
        let ran = ran.clone();
        let job = move || {
            ran.fetch_add(1, Ordering::SeqCst);
        };
        line.add("a", key(n), false, Box::new(job));
    }
    let taken = std::mem::take(&mut *lock(&workers));
    assert_eq!(taken.len(), AT_ONCE);
    taken.into_iter().for_each(|worker| worker());
    assert_eq!(ran.load(Ordering::SeqCst), 3);
    line.add("a", key(4), false, Box::new(|| {}));
    line.add("a", key(5), false, Box::new(|| {}));
    assert_eq!(lock(&workers).len(), AT_ONCE);
}

#[test]
fn a_job_that_waits_can_move_up_or_leave_and_one_with_a_seat_cannot() {
    let (line, workers) = held();
    let ran = Arc::new(Mutex::new(Vec::new()));
    let add = |n: u64, first: bool| {
        let ran = ran.clone();
        line.add("a", key(n), first, Box::new(move || lock(&ran).push(n)))
    };
    let now: Vec<bool> = (0..5).map(|n| add(n, false)).collect();
    assert_eq!(now, [true, true, false, false, false]);
    assert!(!line.move_up("a", &key(1)));
    assert!(line.take("a", &key(1)).is_none());
    assert!(!line.move_up("a", &key(9)));
    assert!(!line.move_up("b", &key(4)));
    assert!(line.move_up("a", &key(4)));
    assert!(line.take("a", &key(2)).is_some());
    assert!(line.take("a", &key(2)).is_none());
    assert!(add(5, true));
    let taken = std::mem::take(&mut *lock(&workers));
    taken.into_iter().for_each(|worker| worker());
    assert_eq!(*lock(&ran), [5, 4, 0, 1, 3]);
    assert!(add(6, false));
}

#[test]
fn a_thread_that_never_starts_lets_its_jobs_go() {
    struct Told(Arc<AtomicUsize>);
    impl Drop for Told {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let line = Line::new(Arc::new(drop));
    let let_go = Arc::new(AtomicUsize::new(0));
    for n in 0..3 {
        let told = Told(let_go.clone());
        line.add("a", key(n), false, Box::new(move || drop(told)));
    }
    assert_eq!(let_go.load(Ordering::SeqCst), 3);
}
