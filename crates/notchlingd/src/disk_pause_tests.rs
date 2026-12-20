use super::*;
use crate::disk::GB;
use std::sync::Mutex as StdMutex;

#[derive(Default)]
pub(crate) struct Calls {
    pub running: StdMutex<Vec<u32>>,
    pub stopped: StdMutex<Vec<u32>>,
    pub resumed: StdMutex<Vec<u32>>,
    pub starts: StdMutex<std::collections::HashMap<u32, u64>>,
}

impl Jobs for Calls {
    fn running(&self) -> Vec<u32> {
        self.running.lock().unwrap().clone()
    }

    fn stop(&self, pid: u32) {
        self.stopped.lock().unwrap().push(pid);
    }

    fn resume(&self, pid: u32) {
        self.resumed.lock().unwrap().push(pid);
    }

    fn start(&self, pid: u32) -> Option<u64> {
        self.starts.lock().unwrap().get(&pid).copied()
    }
}

fn space(free_gb: u64) -> Space {
    Space {
        free: free_gb * GB,
        total: 500 * GB,
    }
}

fn rig(pids: &[u32]) -> (tempfile::TempDir, Arc<Calls>, Arc<Pause>) {
    let dir = tempfile::tempdir().unwrap();
    let calls = Arc::new(Calls::default());
    *calls.running.lock().unwrap() = pids.to_vec();
    let pause = Pause::new(dir.path().to_path_buf(), calls.clone());
    (dir, calls, pause)
}

#[test]
fn under_the_threshold_with_running_jobs_they_are_stopped_once() {
    let (_dir, calls, pause) = rig(&[11, 12]);
    let Step::Paused(paused) = pause.step(space(8), Thresholds::default(), 5) else {
        panic!("not paused");
    };
    assert_eq!(paused.id, "disk-paused:5");
    assert_eq!(*calls.stopped.lock().unwrap(), [11, 12]);
    assert_eq!(pause.step(space(8), Thresholds::default(), 6), Step::Quiet);
    assert_eq!(calls.stopped.lock().unwrap().len(), 2);
}

#[test]
fn nothing_is_paused_with_no_writing_jobs_or_with_room() {
    let (_dir, calls, pause) = rig(&[]);
    assert_eq!(pause.step(space(5), Thresholds::default(), 1), Step::Quiet);
    *calls.running.lock().unwrap() = vec![3];
    assert_eq!(pause.step(space(10), Thresholds::default(), 2), Step::Quiet);
    assert!(calls.stopped.lock().unwrap().is_empty());
}

#[test]
fn the_jobs_go_on_when_space_is_back_above_the_start_threshold() {
    let (dir, calls, pause) = rig(&[7]);
    pause.step(space(8), Thresholds::default(), 1);
    assert_eq!(pause.step(space(25), Thresholds::default(), 2), Step::Quiet);
    assert!(calls.resumed.lock().unwrap().is_empty());
    let Step::Resumed(paused) = pause.step(space(41), Thresholds::default(), 3) else {
        panic!("not resumed");
    };
    assert_eq!(paused.pids, [7]);
    assert_eq!(*calls.resumed.lock().unwrap(), [7]);
    assert!(pause.paused().is_none());
    assert!(!file_of(dir.path()).exists());
}

#[test]
fn resume_by_the_user_goes_on_and_does_not_pause_again_until_space_returns() {
    let (_dir, calls, pause) = rig(&[7]);
    pause.step(space(8), Thresholds::default(), 1);
    assert!(pause.resume_by_user().is_some());
    assert_eq!(*calls.resumed.lock().unwrap(), [7]);
    assert_eq!(pause.step(space(8), Thresholds::default(), 2), Step::Quiet);
    assert_eq!(calls.stopped.lock().unwrap().len(), 1);
    assert_eq!(pause.step(space(12), Thresholds::default(), 3), Step::Quiet);
    assert!(matches!(
        pause.step(space(8), Thresholds::default(), 4),
        Step::Paused(_)
    ));
    assert_eq!(calls.stopped.lock().unwrap().len(), 2);
}

#[test]
fn a_pause_level_above_the_start_level_does_not_flap() {
    let high = Thresholds {
        write_gb: 40,
        warn_gb: 60,
        pause_gb: 50,
    };
    let (_dir, calls, pause) = rig(&[7]);
    assert!(matches!(pause.step(space(45), high, 1), Step::Paused(_)));
    assert_eq!(pause.step(space(45), high, 2), Step::Quiet);
    assert_eq!(pause.step(space(49), high, 3), Step::Quiet);
    assert!(calls.resumed.lock().unwrap().is_empty());
    assert!(matches!(pause.step(space(51), high, 4), Step::Resumed(_)));
    assert_eq!(*calls.stopped.lock().unwrap(), [7]);
}

#[test]
fn a_reused_process_id_is_not_continued() {
    let (_dir, calls, pause) = rig(&[7, 8]);
    calls.starts.lock().unwrap().insert(7, 100);
    calls.starts.lock().unwrap().insert(8, 200);
    pause.step(space(8), Thresholds::default(), 1);
    calls.starts.lock().unwrap().insert(8, 999);
    assert!(matches!(
        pause.step(space(50), Thresholds::default(), 2),
        Step::Resumed(_)
    ));
    assert_eq!(*calls.resumed.lock().unwrap(), [7]);
}

#[test]
fn a_pause_saved_without_start_times_still_continues_its_jobs() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(file_of(dir.path()), br#"{"id":"disk-paused:1","pids":[5]}"#).unwrap();
    let calls = Arc::new(Calls::default());
    let pause = Pause::new(dir.path().to_path_buf(), calls.clone());
    assert!(matches!(
        pause.step(space(8), Thresholds::default(), 2),
        Step::Adopted(_)
    ));
    assert!(matches!(
        pause.step(space(50), Thresholds::default(), 3),
        Step::Resumed(_)
    ));
    assert_eq!(*calls.resumed.lock().unwrap(), [5]);
}

#[test]
fn a_process_started_during_the_pause_is_stopped_too() {
    let mut scans = vec![vec![2], vec![2, 3], vec![2, 3, 4], vec![2, 3, 4]].into_iter();
    let mut sent = Vec::new();
    let seen = converge(1, &mut |_| scans.next().unwrap_or_default(), &mut |pid| {
        sent.push(pid)
    });
    assert_eq!(sent, [1, 2, 3, 4]);
    assert_eq!(seen, [1, 2, 3, 4]);
}

#[test]
fn the_rescan_stops_after_a_few_rounds_when_processes_keep_appearing() {
    let mut next = 1;
    let mut sent = Vec::new();
    converge(
        1,
        &mut |_| {
            next += 1;
            vec![next]
        },
        &mut |pid| sent.push(pid),
    );
    assert_eq!(sent.len(), MAX_ROUNDS + 1);
}

#[test]
fn a_pause_survives_a_restart_and_is_adopted_with_its_card() {
    let (dir, _calls, pause) = rig(&[9]);
    pause.step(space(8), Thresholds::default(), 1);
    let calls = Arc::new(Calls::default());
    let again = Pause::new(dir.path().to_path_buf(), calls.clone());
    let Step::Adopted(paused) = again.step(space(8), Thresholds::default(), 2) else {
        panic!("not adopted");
    };
    assert_eq!(paused.pids, [9]);
    assert!(calls.stopped.lock().unwrap().is_empty());
    assert!(matches!(
        again.step(space(50), Thresholds::default(), 3),
        Step::Resumed(_)
    ));
    assert_eq!(*calls.resumed.lock().unwrap(), [9]);
}

#[test]
fn a_lower_pause_threshold_from_settings_is_honoured() {
    let (_dir, calls, pause) = rig(&[2]);
    let thresholds = Thresholds {
        write_gb: 40,
        warn_gb: 30,
        pause_gb: 3,
    };
    assert_eq!(pause.step(space(5), thresholds, 1), Step::Quiet);
    assert!(matches!(
        pause.step(space(2), thresholds, 2),
        Step::Paused(_)
    ));
    assert_eq!(*calls.stopped.lock().unwrap(), [2]);
}

#[cfg(unix)]
#[test]
fn a_real_child_is_stopped_and_continued_through_its_group() {
    use std::os::unix::process::CommandExt;
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = child.id();
    let jobs = SystemJobs::new(PathBuf::from("/nowhere"));
    jobs.stop(pid);
    let state = |pid: u32| {
        std::process::Command::new("ps")
            .args(["-o", "state=", "-p", &pid.to_string()])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    let stopped = (0..50).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(40));
        state(pid).starts_with('T')
    });
    jobs.resume(pid);
    let running = (0..50).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(40));
        !state(pid).starts_with('T')
    });
    let _ = child.kill();
    let _ = child.wait();
    assert!(stopped, "the child was not stopped");
    assert!(running, "the child did not continue");
}
