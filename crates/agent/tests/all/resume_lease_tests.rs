#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::cli::{self, Deps};
use notchling_agent::lease::lock_path;
use notchling_agent::secrets::MapEnv;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn transcripts(home: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![home.join("sessions")];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "jsonl") {
                found.push(p);
            }
        }
    }
    found
}

#[test]
fn a_resume_of_a_session_another_process_holds_is_refused_and_writes_nothing() {
    let f = fake();
    let (home, folder) = (temp("lease-home"), temp("lease-folder"));
    f.push(Ok(text_answer("One.")));
    let deps = || Deps {
        env: Box::new(MapEnv::default()),
        http: f.clone(),
        cancel: cancel(),
        default_home: home.to_path_buf(),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal: None,
    };
    let base = |extra: &[&str]| -> Vec<String> {
        let mut a = vec![
            folder.display().to_string(),
            "--base-url".into(),
            "http://127.0.0.1:1/v1".into(),
            "--model".into(),
            "q".into(),
            "--json".into(),
            "--tools".into(),
            "off".into(),
        ];
        a.extend(extra.iter().map(|s| s.to_string()));
        a
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let first = cli::run(&base(&["-p", "hello"]), &mut deps(), &mut out, &mut err);
    assert_eq!(first, 0);
    let v: Value = serde_json::from_slice(&out).unwrap();
    let id = v["session"].as_str().unwrap().to_string();
    let path = transcripts(&home).remove(0);
    let before = std::fs::read(&path).unwrap();
    let lock = lock_path(&home, &id);
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let held = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock)
        .unwrap();
    held.try_lock().unwrap();
    f.push(Ok(text_answer("Two.")));
    out.clear();
    err.clear();
    let refused = cli::run(
        &base(&["-p", "again", "--resume", &id]),
        &mut deps(),
        &mut out,
        &mut err,
    );
    assert_eq!(refused, 1, "{}", String::from_utf8_lossy(&err));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    held.unlock().unwrap();
    out.clear();
    err.clear();
    let again = cli::run(
        &base(&["-p", "again", "--resume", &id]),
        &mut deps(),
        &mut out,
        &mut err,
    );
    assert_eq!(again, 0, "{}", String::from_utf8_lossy(&err));
    assert!(std::fs::read(&path).unwrap().len() > before.len());
}

#[test]
fn a_resume_of_a_held_session_is_refused_before_the_endpoint_is_asked_anything() {
    let f = fake();
    let (home, folder) = (temp("lease-probe-home"), temp("lease-probe-folder"));
    f.push(Ok(text_answer("One.")));
    let deps = || Deps {
        env: Box::new(MapEnv::default()),
        http: f.clone(),
        cancel: cancel(),
        default_home: home.to_path_buf(),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal: None,
    };
    let base = |extra: &[&str]| -> Vec<String> {
        let mut a: Vec<String> = [
            "--base-url",
            "http://127.0.0.1:1/v1",
            "--model",
            "q",
            "--json",
            "--tools",
            "off",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        a.insert(0, folder.display().to_string());
        a.extend(extra.iter().map(|s| s.to_string()));
        a
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let first = cli::run(&base(&["-p", "hello"]), &mut deps(), &mut out, &mut err);
    assert_eq!(first, 0);
    let v: Value = serde_json::from_slice(&out).unwrap();
    let id = v["session"].as_str().unwrap().to_string();
    let lock = lock_path(&home, &id);
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let held = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock)
        .unwrap();
    held.try_lock().unwrap();
    let asked = f.requests().len();
    f.push(Ok(text_answer("Two.")));
    out.clear();
    err.clear();
    let refused = cli::run(
        &base(&["-p", "again", "--resume", &id, "--probe"]),
        &mut deps(),
        &mut out,
        &mut err,
    );
    assert_eq!(refused, 1, "{}", String::from_utf8_lossy(&err));
    assert_eq!(f.requests().len(), asked);
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out),
        String::from_utf8_lossy(&err)
    );
    assert!(said.contains("running somewhere else"), "{said}");
}
