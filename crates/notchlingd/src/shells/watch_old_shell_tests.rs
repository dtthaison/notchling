use super::*;
use crate::inbox_ops_tests::rig as inbox_rig;
use notchling_engine::sessions::Roots;
use notchling_engine::transcript::shells_stop::Outcome;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

const SESSION: &str = "5e5510aa-0000-4000-8000-000000000077";
const T0: u64 = 1_800_000_000;

fn launch_lines(shell: &str, output: &str) -> String {
    let call = json!({
        "type": "assistant",
        "timestamp": "2026-11-21T07:00:00.000Z",
        "message": {
            "role": "assistant",
            "content": [{
                "type": "tool_use",
                "id": "toolu_old",
                "name": "Bash",
                "input": {"command": "cargo watch", "run_in_background": true}
            }]
        }
    });
    let result = json!({
        "type": "user",
        "timestamp": "2026-11-21T07:00:01.000Z",
        "message": {
            "role": "user",
            "content": [{
                "type": "tool_result",
                "tool_use_id": "toolu_old",
                "is_error": false,
                "content": format!(
                    "Command running in background with ID: {shell}. Output is being written to: {output}"
                )
            }]
        }
    });
    format!("{call}\n{result}\n")
}

#[test]
fn stop_on_stuck_card_stops_shell_launched_before_window() {
    let dir = tempfile::tempdir().unwrap();
    let transcript = dir.path().join(format!("{SESSION}.jsonl"));
    let output_path = dir
        .path()
        .join("b-old.output")
        .to_string_lossy()
        .into_owned();
    let transcript_text = transcript.to_string_lossy().into_owned();
    fs::write(&transcript, launch_lines("b-old", &output_path)).unwrap();

    let inbox = inbox_rig();
    let acting = Arc::new(Acting::in_memory(true));
    let clock = Arc::new(AtomicU64::new(T0));
    let live = Arc::new(Mutex::new(vec![77]));
    let stopped: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let missing = dir.path().join("missing");
    let ops = Arc::new(
        ShellsOps::new(Roots::new(&missing, &missing))
            .with_seams(
                {
                    let live = live.clone();
                    let output_path = output_path.clone();
                    Arc::new(move |paths| {
                        let pids = live.lock().unwrap().clone();
                        paths
                            .iter()
                            .filter(|p| **p == output_path)
                            .map(|p| (p.clone(), pids.clone()))
                            .collect()
                    })
                },
                {
                    let stopped = stopped.clone();
                    let live = live.clone();
                    Arc::new(move |request, _| {
                        stopped
                            .lock()
                            .unwrap()
                            .push((request.session.to_string(), request.id.to_string()));
                        live.lock().unwrap().clear();
                        Ok(Outcome {
                            targets: 1,
                            killed: 1,
                            survivors: 0,
                            left: Vec::new(),
                        })
                    })
                },
                {
                    let clock = clock.clone();
                    Arc::new(move || clock.load(Ordering::SeqCst) as f64)
                },
                None,
            )
            .with_session_owner(Arc::new(|_| Some(4242))),
    );
    let candidates: Candidates = {
        let t = transcript_text.clone();
        Arc::new(move || {
            vec![Candidate {
                name: "Old Shell".into(),
                transcript: t.clone(),
            }]
        })
    };
    let mut watch = ShellsWatch::new(ops, inbox.ops.clone(), acting, candidates);
    watch.cpu = Arc::new(|| {
        Some(vec![CpuProc {
            pid: 77,
            ppid: 1,
            cpu_ms: 4_000,
        }])
    });
    watch.size = Arc::new(|_| Some(10));

    watch.tick();

    let chunk = format!(
        r#"{{"type":"user","message":{{"role":"user","content":"{}"}}}}"#,
        "p".repeat(10_000)
    ) + "\n";
    let pad: String = chunk.repeat(100);
    for _ in 0..5 {
        let mut f = OpenOptions::new().append(true).open(&transcript).unwrap();
        f.write_all(pad.as_bytes()).unwrap();
        drop(f);
        clock.fetch_add(60, Ordering::SeqCst);
        watch.tick();
    }
    for _ in 0..6 {
        clock.fetch_add(60, Ordering::SeqCst);
        watch.tick();
    }

    assert!(!conversation::is_current(&transcript_text));
    let open: Vec<Item> = inbox
        .ops
        .own_items()
        .into_iter()
        .filter(|i| i.kind == Kind::ShellStuck && i.state == State::Open)
        .collect();
    assert_eq!(open.len(), 1);
    let out = inbox
        .ops
        .decide(&open[0].id, ActionId::Stop, "mac")
        .unwrap();
    assert!(out.answered);
    watch.drain();
    assert_eq!(
        stopped.lock().unwrap().as_slice(),
        &[(SESSION.to_string(), "b-old".to_string())]
    );
    assert!(
        !conversation::is_current(&transcript_text),
        "stopping must not warm the shared conversation cache"
    );
}
