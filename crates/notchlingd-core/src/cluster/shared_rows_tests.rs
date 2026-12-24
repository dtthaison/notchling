use super::*;
use notchling_local_api::ErrorCode;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::Barrier;

const KEEP: Duration = Duration::from_millis(1_800);

type Answer = Result<Option<Vec<Value>>, ApiError>;

#[derive(Default)]
struct Counted {
    built: AtomicUsize,
    takes: Duration,
    answers: Mutex<Vec<Answer>>,
}

impl LocalRows for Counted {
    fn rows(&self) -> Result<Vec<Value>, ApiError> {
        Ok(Vec::new())
    }

    fn complete_rows(&self) -> Answer {
        let n = self.built.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(self.takes);
        let mut answers = self.answers.lock().unwrap();
        if answers.is_empty() {
            Ok(Some(vec![json!({ "id": n })]))
        } else {
            answers.remove(0)
        }
    }
}

fn shared(rows: &Arc<Counted>) -> (SharedRows, Arc<Mutex<Instant>>) {
    let now = Arc::new(Mutex::new(Instant::now()));
    let read = now.clone();
    let clock = Box::new(move || *read.lock().unwrap());
    (SharedRows::with_clock(rows.clone(), KEEP, clock), now)
}

#[test]
fn two_callers_within_the_time_build_once_and_after_it_again() {
    let rows = Arc::new(Counted::default());
    let (shared, now) = shared(&rows);
    let first = shared.complete_rows().unwrap();
    *now.lock().unwrap() += Duration::from_millis(1_700);
    assert_eq!(shared.complete_rows().unwrap(), first);
    assert_eq!(rows.built.load(Ordering::SeqCst), 1);
    *now.lock().unwrap() += Duration::from_millis(100);
    assert_ne!(shared.complete_rows().unwrap(), first);
    assert_eq!(rows.built.load(Ordering::SeqCst), 2);
}

#[test]
fn an_error_and_a_partial_answer_are_not_kept() {
    let rows = Arc::new(Counted::default());
    *rows.answers.lock().unwrap() =
        vec![Err(ApiError::new(ErrorCode::Failed, "not yet")), Ok(None)];
    let (shared, _now) = shared(&rows);
    assert!(shared.complete_rows().is_err());
    assert_eq!(shared.complete_rows().unwrap(), None);
    assert!(shared.complete_rows().unwrap().is_some());
    assert!(shared.complete_rows().unwrap().is_some());
    assert_eq!(rows.built.load(Ordering::SeqCst), 3);
}

#[test]
fn two_threads_at_the_same_moment_build_once() {
    let rows = Arc::new(Counted {
        takes: Duration::from_millis(200),
        ..Counted::default()
    });
    let shared = Arc::new(SharedRows::new(rows.clone(), KEEP));
    let start = Arc::new(Barrier::new(2));
    let (sent, got) = mpsc::channel();
    for _ in 0..2 {
        let (shared, start, sent) = (shared.clone(), start.clone(), sent.clone());
        std::thread::spawn(move || {
            start.wait();
            sent.send(shared.complete_rows().ok().flatten()).ok();
        });
    }
    let deadline = Duration::from_secs(10);
    let first = got.recv_timeout(deadline).expect("the first caller");
    let second = got.recv_timeout(deadline).expect("the second caller");
    assert_eq!(first, second);
    assert_eq!(rows.built.load(Ordering::SeqCst), 1);
}
