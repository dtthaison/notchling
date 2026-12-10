use super::*;
use std::path::PathBuf;
use std::time::Instant;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-gate-run-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn every_waiter_on_one_run_gets_its_result() {
    let done: Done = Arc::new((Mutex::new(None), Condvar::new()));
    let waiters: Vec<_> = (0..2)
        .map(|_| {
            let done = done.clone();
            std::thread::spawn(move || {
                let started = Instant::now();
                let got = wait_on(&done, Duration::from_secs(10));
                (got, started.elapsed())
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(100));
    {
        let (slot, signal) = &*done;
        *lock(slot) = Some(Ok(json!({"run": 1})));
        signal.notify_all();
    }
    for waiter in waiters {
        let (got, took) = waiter.join().unwrap();
        assert_eq!(got, Some(Ok(json!({"run": 1}))));
        assert!(took < Duration::from_secs(5));
    }
}

fn git_in(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", dir.join("no-config"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn editing_a_file_in_an_untracked_folder_changes_the_tree() {
    let dir = temp("untracked");
    if !git_in(&dir, &["init", "-q"]) {
        return;
    }
    let folder = dir.join("new");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.rs"), "one").unwrap();
    let before = git_tree(&dir).unwrap();
    std::fs::write(folder.join("a.rs"), "one and two").unwrap();
    let after = git_tree(&dir).unwrap();
    assert_ne!(before, after);
    let _ = std::fs::remove_dir_all(&dir);
}
