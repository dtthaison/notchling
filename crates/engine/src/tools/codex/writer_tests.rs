use super::*;
use crate::sessions::AgentGroup;
use crate::tools::codex::list;
use serde_json::json;

const ID: &str = "019a5c3e-aaaa-7bbb-8ccc-000000000009";

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn home(name: &str) -> Home {
    let dir = std::env::temp_dir().join(format!("nl-writer-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    Home(dir)
}

fn killed_mid_turn(home: &Path) -> PathBuf {
    let day = home.join("sessions/2026/12/26");
    std::fs::create_dir_all(&day).unwrap();
    let rollout = day.join(format!("rollout-2026-12-26T08-00-00-{ID}.jsonl"));
    let meta = json!({"timestamp": "2026-12-26T08:00:00.000Z", "type": "session_meta",
                      "payload": {"id": ID, "cwd": "/w/api"}});
    let began = json!({"timestamp": "2026-12-26T08:00:01.000Z", "type": "event_msg",
                       "payload": {"type": "task_started"}});
    std::fs::write(&rollout, format!("{meta}\n{began}\n")).unwrap();
    rollout
}

fn reads_working(rollout: &Path) -> bool {
    list::session(rollout).expect("a row").group == AgentGroup::Working
}

#[test]
fn a_turn_without_an_end_is_working_only_while_somebody_writes_it() {
    let home = home("killed");
    let rollout = killed_mid_turn(&home.0);
    assert!(reads_working(&rollout), "an older Codex keeps no locks");
    let locks = home.0.join(LOCKS);
    std::fs::create_dir_all(&locks).unwrap();
    assert!(!reads_working(&rollout), "nobody took a lock");
    let lock = File::create(locks.join(format!("{ID}.lock"))).unwrap();
    assert!(!reads_working(&rollout), "the lock's owner is gone");
    lock.try_lock().unwrap();
    assert!(reads_working(&rollout), "a terminal runs it");
    lock.unlock().unwrap();
    assert!(!reads_working(&rollout), "it was killed");
}

#[test]
fn a_name_that_is_no_session_is_never_locked() {
    let home = home("no-session");
    assert!(!locked(&home.0, "../x"));
}

#[cfg(unix)]
#[test]
fn the_end_of_a_turn_frees_the_lock_even_while_a_program_it_started_runs() {
    let home = home("left-child");
    std::fs::create_dir_all(home.0.join(LOCKS)).unwrap();
    let taken = lock(&home.0, ID).unwrap().unwrap();
    let inherited = taken.file.try_clone().unwrap();
    drop(taken);
    assert!(!locked(&home.0, ID), "a dev server keeps the session busy");

    let taken = lock(&home.0, ID).unwrap().unwrap();
    let codex = taken.file.try_clone().unwrap();
    taken.leave_with_child();
    assert!(locked(&home.0, ID), "Codex still writes the session");
    drop(codex);
    assert!(!locked(&home.0, ID));
    drop(inherited);
}
