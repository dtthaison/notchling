use super::{is_current, open_shells, open_shells_of, read_shared, OpenShellsReader, MAX_LINE};
use crate::transcript::model::BackgroundShell;
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

static CACHE_GUARD: Mutex<()> = Mutex::new(());

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("nl-open-shells-{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn repo_file(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(rel)
}

fn call(id: &str, name: &str, input: &str) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"2026-12-29T07:00:00Z","message":{{"id":"m-{id}","role":"assistant","content":[{{"type":"tool_use","id":"{id}","name":"{name}","input":{input}}}]}}}}"#
    ) + "\n"
}

fn result(id: &str, content: &str, is_error: bool) -> String {
    format!(
        r#"{{"type":"user","timestamp":"2026-12-29T07:00:01Z","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"{id}","content":"{content}","is_error":{is_error}}}]}}}}"#
    ) + "\n"
}

fn launch(call_id: &str, shell: &str) -> String {
    call(
        call_id,
        "Bash",
        &format!(r#"{{"command":"sleep 600","description":"wait {shell}","run_in_background":true}}"#),
    ) + &result(
        call_id,
        &format!(
            "Command running in background with ID: {shell}. Output is being written to: tmp/{shell}.output"
        ),
        false,
    )
}

fn notification(id: &str, status: &str) -> String {
    format!(
        r#"{{"type":"queue-operation","operation":"enqueue","content":"<task-notification>\n<task-id>{id}</task-id>\n<status>{status}</status>\n</task-notification>"}}"#
    ) + "\n"
}

fn stop(call_id: &str, tool: &str, key: &str, shell: &str, is_error: bool) -> String {
    call(call_id, tool, &format!(r#"{{"{key}":"{shell}"}}"#))
        + &result(call_id, "stopped", is_error)
}

fn expected(path: &Path) -> Vec<BackgroundShell> {
    let text = path.to_string_lossy();
    open_shells_of(&read_shared(&text))
}

#[test]
fn table_matches_read_shared_across_existing_shell_fixtures() {
    let _guard = CACHE_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let fixtures = [
        "crates/engine/tests/fixtures/background-job/main.jsonl",
        "crates/engine/tests/fixtures/background-job/agent-shells.jsonl",
        "crates/engine/tests/fixtures/shell-titles/main.jsonl",
        "crates/engine/tests/fixtures/ask/main.jsonl",
        "crates/engine/tests/fixtures/queue/2.1.325/task_notification.jsonl",
        "crates/engine/tests/fixtures/queue/2.1.325/notification_first.jsonl",
        "crates/engine/tests/fixtures/queue/2.1.322/task_notification.jsonl",
        "crates/engine/tests/fixtures/queue/2.1.322/notification_first.jsonl",
        "crates/engine/tests/fixtures/queue/lost-queue.jsonl",
        "crates/app/fixtures/chat/claude/projects/-Users-me-work-notchling/fix-the-bug.jsonl",
        "crates/app/fixtures/chat/claude/projects/-Users-me-work-notchling/shell-mode.jsonl",
    ];
    let dir = scratch("fixtures");
    let reader = OpenShellsReader::new();
    let mut saw_open = false;
    for (idx, rel) in fixtures.iter().enumerate() {
        let src = repo_file(rel);
        let copy = dir.join(format!("fixture-{idx}.jsonl"));
        fs::copy(&src, &copy).unwrap();
        let path = copy.to_string_lossy();
        let want = expected(&copy);
        if !want.is_empty() {
            saw_open = true;
        }
        let got = reader.read(&path).unwrap();
        assert_eq!(got, want, "{rel}");
        assert_eq!(open_shells(&path), want, "one-shot {rel}");
    }
    assert!(saw_open, "at least one fixture must have an open shell");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn table_matches_read_shared_for_shell_rules_and_edge_cases() {
    let _guard = CACHE_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch("cases");
    let oversized_launch =
        launch("t-over", "b-over").replace("sleep 600", &"x".repeat(MAX_LINE + 100));
    let oversized_note = format!(
        r#"{{"type":"user","message":{{"role":"user","content":"<task-notification><task-id>b-open</task-id><status>completed</status></task-notification>{}"}}}}"#,
        "z".repeat(MAX_LINE + 100)
    ) + "\n";
    let compact =
        r#"{"type":"system","subtype":"compact_boundary","compactMetadata":{"postTokens":123}}"#
            .to_string()
            + "\n";
    let compact_summary =
        r#"{"type":"user","isCompactSummary":true,"message":{"role":"user","content":"summary"}}"#
            .to_string()
            + "\n";
    let sidechain_launch = launch("t-side", "b-side")
        .replace(r#""type":"user""#, r#""type":"user","isSidechain":true"#);
    let sidechain_note = notification("b-open", "completed").replace(
        r#""type":"queue-operation""#,
        r#""type":"queue-operation","isSidechain":true"#,
    );
    let meta_result =
        launch("t-meta", "b-meta").replace(r#""type":"user""#, r#""type":"user","isMeta":true"#);
    let agent_end = call("t-ag", "Agent", r#"{"description":"bg"}"#)
        + r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t-ag","content":"done"}]},"toolUseResult":{"agentId":"b-ag","status":"completed"}}"#
        + "\n";
    let cases: Vec<(&str, String)> = vec![
        ("open_only", launch("t1", "b1")),
        (
            "notification_finishes",
            launch("t1", "b1") + &notification("b1", "completed"),
        ),
        (
            "notification_before_launch",
            notification("b1", "completed") + &launch("t1", "b1"),
        ),
        (
            "task_stop_kills",
            launch("t1", "b1") + &stop("t2", "TaskStop", "task_id", "b1", false),
        ),
        (
            "kill_shell_kills",
            launch("t1", "b1") + &stop("t2", "KillShell", "shell_id", "b1", false),
        ),
        (
            "failed_stop_keeps_open",
            launch("t1", "b1") + &stop("t2", "TaskStop", "task_id", "b1", true),
        ),
        ("finished_agent_result", launch("t1", "b-ag") + &agent_end),
        (
            "compaction_keeps_open",
            launch("t1", "b1") + &compact + &compact_summary,
        ),
        (
            "sidechain_ignored",
            launch("t1", "b-open") + &sidechain_launch + &sidechain_note,
        ),
        ("meta_result_ignored", meta_result),
        (
            "oversized_ignored",
            launch("t1", "b-open") + &oversized_launch + &oversized_note,
        ),
        (
            "half_written_last_line",
            launch("t1", "b1") + &notification("b1", "completed")[..25],
        ),
        (
            "mixed_open_and_closed",
            launch("t1", "b1")
                + &launch("t2", "b2")
                + &notification("b1", "completed")
                + &launch("t3", "b3")
                + &stop("t4", "TaskStop", "task_id", "b3", false),
        ),
        (
            "notification_escaped_slash",
            launch("t1", "b1")
                + r#"{"type":"user","message":{"role":"user","content":"<task-notification><task-id>b1<\/task-id><status>completed<\/status><\/task-notification>"}}"#
                + "\n",
        ),
    ];
    let reader = OpenShellsReader::new();
    for (name, content) in &cases {
        let path = dir.join(format!("{name}.jsonl"));
        fs::write(&path, content).unwrap();
        let text = path.to_string_lossy();
        let want = expected(&path);
        let got = reader.read(&text).unwrap();
        assert_eq!(got, want, "{name}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn feeding_in_random_pieces_matches_read_shared() {
    let _guard = CACHE_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch("pieces");
    let full = launch("t1", "b1")
        + &call("t-noise", "Read", r#"{"file_path":"src/main.rs"}"#)
        + &result("t-noise", "fn main() {}", false)
        + &launch("t2", "b2")
        + &notification("b1", "completed")
        + &stop("t3", "TaskStop", "task_id", "b2", true)
        + &launch("t4", "b3")
        + &stop("t5", "KillShell", "bash_id", "b2", false)
        + r#"{"type":"system","subtype":"compact_boundary"}"#
        + "\n"
        + &launch("t6", "b4");
    let bytes = full.as_bytes();
    let path = dir.join("stream.jsonl");
    fs::write(&path, b"").unwrap();
    let text = path.to_string_lossy().into_owned();
    let reader = OpenShellsReader::new();
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut pos = 0;
    while pos < bytes.len() {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let step = ((seed >> 33) % 73 + 1) as usize;
        let end = (pos + step).min(bytes.len());
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(&bytes[pos..end]).unwrap();
        drop(f);
        pos = end;
        let got = reader.read(&text).unwrap();
        let want = expected(&path);
        assert_eq!(got, want, "at byte {pos}/{}", bytes.len());
    }
    assert_eq!(reader.read(&text).unwrap().len(), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn shrink_replace_and_same_size_rewrite_reread_cleanly() {
    let _guard = CACHE_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch("replace");
    let path = dir.join("s.jsonl");
    let text = path.to_string_lossy().into_owned();
    let reader = OpenShellsReader::new();

    fs::write(&path, launch("t1", "b1") + &launch("t2", "b2")).unwrap();
    assert_eq!(reader.read(&text).unwrap().len(), 2);

    fs::write(&path, launch("t1", "b1")).unwrap();
    assert_eq!(reader.read(&text).unwrap(), expected(&path));
    assert_eq!(reader.read(&text).unwrap().len(), 1);

    let replacement = dir.join("s-new.jsonl");
    fs::write(&replacement, launch("t9", "b9")).unwrap();
    let file = OpenOptions::new().write(true).open(&replacement).unwrap();
    let replaced_at = std::time::SystemTime::now() + std::time::Duration::from_secs(1);
    file.set_modified(replaced_at).unwrap();
    drop(file);
    fs::rename(&replacement, &path).unwrap();
    let got = reader.read(&text).unwrap();
    let copied = dir.join("s-copy.jsonl");
    fs::copy(&path, &copied).unwrap();
    assert_eq!(got, expected(&copied));
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].id, "b9");

    let rewritten = launch("t9", "b8");
    assert_eq!(rewritten.len(), launch("t9", "b9").len());
    let file = OpenOptions::new().write(true).open(&path).unwrap();
    fs::write(&path, rewritten).unwrap();
    let later_time = std::time::SystemTime::now() + std::time::Duration::from_secs(2);
    file.set_modified(later_time).unwrap();
    let got = reader.read(&text).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].id, "b8");

    let mut keep = HashSet::new();
    reader.retain(&keep);
    assert!(reader.cached(&text).is_none());
    keep.insert(text.as_str());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn continued_session_merges_earlier_finished_agents_like_read_shared() {
    let _guard = CACHE_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch("continued");
    let earlier_id = "00000000-0000-4000-8000-0000000000a1";
    let later_id = "00000000-0000-4000-8000-0000000000b2";
    let earlier = dir.join(format!("{earlier_id}.jsonl"));
    let later = dir.join(format!("{later_id}.jsonl"));
    let link = format!(
        r#"{{"type":"continued-in","sessionId":"{earlier_id}","continuedInSessionId":"{later_id}","timestamp":"2026-12-29T07:05:00Z"}}"#
    ) + "\n";
    fs::write(&earlier, notification("b1", "completed") + &link).unwrap();
    fs::write(&later, launch("t1", "b1") + &launch("t2", "b2")).unwrap();
    let reader = OpenShellsReader::new();
    let later_text = later.to_string_lossy();
    let want = expected(&later);
    let got = reader.read(&later_text).unwrap();
    assert_eq!(got, want);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].id, "b2");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn narrow_reader_uses_same_tail_window_and_never_fills_conversation_caches() {
    let _guard = CACHE_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch("window");
    let path = dir.join("big.jsonl");
    let pad = r#"{"type":"user","message":{"role":"user","content":""#.to_string()
        + &"p".repeat(600)
        + r#""}}"#
        + "\n";
    let mut text = launch("t-old", "b-old");
    for _ in 0..12 {
        text.push_str(&pad);
    }
    text.push_str(&launch("t-new", "b-new"));
    fs::write(&path, text).unwrap();
    let p = path.to_string_lossy();
    let reader = OpenShellsReader::with_budget(4_000);
    let got = reader.read(&p).unwrap();
    assert!(!is_current(&p));
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].id, "b-new");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn large_file_over_default_window_matches_read_shared() {
    let _guard = CACHE_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch("large-window");
    let path = dir.join("large.jsonl");
    let pad = format!(
        r#"{{"type":"user","message":{{"role":"user","content":"{}"}}}}"#,
        "p".repeat(10_000)
    ) + "\n";
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&path)
        .unwrap();
    file.write_all(launch("t-old", "b-old").as_bytes()).unwrap();
    for _ in 0..500 {
        file.write_all(pad.as_bytes()).unwrap();
    }
    file.write_all(launch("t-new", "b-new").as_bytes()).unwrap();
    drop(file);
    let p = path.to_string_lossy();
    let reader = OpenShellsReader::new();
    let got = reader.read(&p).unwrap();
    assert!(!is_current(&p));
    let want = expected(&path);
    assert_eq!(got, want);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].id, "b-new");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn missing_transcript_returns_error_and_keeps_cached_state() {
    let dir = scratch("missing");
    let path = dir.join("gone.jsonl");
    fs::write(&path, launch("t1", "b1")).unwrap();
    let p = path.to_string_lossy().into_owned();
    let reader = OpenShellsReader::new();
    let first = reader.read(&p).unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].id, "b1");

    fs::remove_file(&path).unwrap();
    let err = reader.read(&p).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    let cached = reader.cached(&p).unwrap();
    assert_eq!(cached.len(), 1);
    assert_eq!(cached[0].id, "b1");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn incremental_reads_keep_shell_open_past_budget() {
    let dir = scratch("incremental");
    let path = dir.join("grow.jsonl");
    let text = path.to_string_lossy().into_owned();
    let reader = OpenShellsReader::with_budget(4_000);
    fs::write(&path, launch("t-old", "b-old")).unwrap();
    let got = reader.read(&text).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].id, "b-old");

    let step = format!(
        r#"{{"type":"user","message":{{"role":"user","content":"{}"}}}}"#,
        "p".repeat(300)
    ) + "\n";
    let mut appended = 0usize;
    while appended < 6_000 {
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(step.as_bytes()).unwrap();
        drop(f);
        appended += step.len();
        let got = reader.read(&text).unwrap();
        assert_eq!(got.len(), 1, "shell lost after {appended} bytes");
        assert_eq!(got[0].id, "b-old");
    }
    assert!(!is_current(&text));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn touch_keeps_old_open_shell_and_same_size_rewrite_resets() {
    let dir = scratch("touch");
    let path = dir.join("touch.jsonl");
    let text = path.to_string_lossy().into_owned();
    let reader = OpenShellsReader::with_budget(4_000);
    let pad = format!(
        r#"{{"type":"user","message":{{"role":"user","content":"{}"}}}}"#,
        "p".repeat(500)
    ) + "\n";
    fs::write(&path, launch("t-old", "b-old")).unwrap();
    assert_eq!(reader.read(&text).unwrap()[0].id, "b-old");
    for _ in 0..12 {
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(pad.as_bytes()).unwrap();
        drop(f);
        assert_eq!(reader.read(&text).unwrap()[0].id, "b-old");
    }

    let before_touch = fs::read(&path).unwrap();
    let later_time = std::time::SystemTime::now() + std::time::Duration::from_secs(2);
    OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(later_time)
        .unwrap();
    assert_eq!(
        reader.read(&text).unwrap().len(),
        1,
        "plain touch must keep old open shell"
    );

    let tail_partial = br#"{"type":"user","message":{"role":"user","content":"abcd"#;
    let mut with_partial = before_touch.clone();
    with_partial.extend_from_slice(tail_partial);
    fs::write(&path, &with_partial).unwrap();
    OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(later_time + std::time::Duration::from_secs(2))
        .unwrap();
    assert_eq!(reader.read(&text).unwrap().len(), 1);

    let mut same_size_tail = before_touch.clone();
    same_size_tail.extend_from_slice(br#"{"type":"user","message":{"role":"user","content":"wxyz"#);
    assert_eq!(same_size_tail.len(), with_partial.len());
    fs::write(&path, &same_size_tail).unwrap();
    OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(later_time + std::time::Duration::from_secs(4))
        .unwrap();
    assert_eq!(
        reader.read(&text).unwrap().len(),
        1,
        "same-size change after offset must keep old open shell"
    );

    let mut rewritten = same_size_tail.clone();
    let at = rewritten.windows(5).position(|w| w == b"b-old").unwrap();
    rewritten[at..at + 5].copy_from_slice(b"b-new");
    assert_eq!(rewritten.len(), same_size_tail.len());
    fs::write(&path, &rewritten).unwrap();
    OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(later_time + std::time::Duration::from_secs(6))
        .unwrap();
    assert!(
        reader.read(&text).unwrap().is_empty(),
        "real rewrite before offset must reset"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn continued_session_does_not_reread_unchanged_earlier_file() {
    let dir = scratch("continued-cache");
    let earlier_id = "00000000-0000-4000-8000-0000000000c1";
    let later_id = "00000000-0000-4000-8000-0000000000d2";
    let earlier = dir.join(format!("{earlier_id}.jsonl"));
    let later = dir.join(format!("{later_id}.jsonl"));
    let pad = format!(
        r#"{{"type":"user","isMeta":true,"message":{{"role":"user","content":"{}"}}}}"#,
        "m".repeat(1_000)
    ) + "\n";
    let link = format!(
        r#"{{"type":"continued-in","sessionId":"{earlier_id}","continuedInSessionId":"{later_id}","timestamp":"2026-12-29T07:05:00Z"}}"#
    ) + "\n";
    let mut earlier_body = notification("b1", "completed");
    for _ in 0..30 {
        earlier_body.push_str(&pad);
    }
    earlier_body.push_str(&link);
    fs::write(&earlier, &earlier_body).unwrap();
    fs::write(&later, launch("t1", "b1") + &launch("t2", "b2")).unwrap();

    let reader = OpenShellsReader::new();
    let later_text = later.to_string_lossy().into_owned();
    let got = reader.read(&later_text).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].id, "b2");

    let read_before = reader.read_bytes();
    let extra = r#"{"type":"progress","data":"tick"}"#.to_string() + "\n";
    let mut f = OpenOptions::new().append(true).open(&later).unwrap();
    f.write_all(extra.as_bytes()).unwrap();
    drop(f);
    let got_again = reader.read(&later_text).unwrap();
    assert_eq!(got_again.len(), 1);
    assert_eq!(got_again[0].id, "b2");
    let delta = reader.read_bytes() - read_before;
    assert!(
        delta < 10_000,
        "must not re-read {} byte earlier file (delta={delta})",
        earlier_body.len()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hundred_kb_growth_reads_about_hundred_kb() {
    let dir = scratch("growth-bytes");
    let path = dir.join("big.jsonl");
    let line = format!(
        r#"{{"type":"user","message":{{"role":"user","content":"{}"}}}}"#,
        "p".repeat(1_000)
    ) + "\n";
    let mut f = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&path)
        .unwrap();
    f.write_all(launch("t-old", "b-old").as_bytes()).unwrap();
    for _ in 0..5_000 {
        f.write_all(line.as_bytes()).unwrap();
    }
    drop(f);

    let p = path.to_string_lossy().into_owned();
    let reader = OpenShellsReader::new();
    assert!(reader.read(&p).unwrap().is_empty());

    let read_before = reader.read_bytes();
    let parsed_before = reader.parsed_bytes();
    let mut appended = 0usize;
    let mut f = OpenOptions::new().append(true).open(&path).unwrap();
    while appended < 100_000 {
        f.write_all(line.as_bytes()).unwrap();
        appended += line.len();
    }
    drop(f);

    assert!(reader.read(&p).unwrap().is_empty());
    let read_delta = reader.read_bytes() - read_before;
    let parsed_delta = reader.parsed_bytes() - parsed_before;
    assert_eq!(parsed_delta, appended as u64);
    assert!(
        read_delta >= appended as u64 && read_delta < (appended as u64) + 16_384,
        "expected ~{appended} bytes read, got {read_delta}"
    );
    assert_eq!(reader.read(&p).unwrap().len(), 0);
    assert_eq!(reader.read_bytes() - read_before, read_delta);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn one_file_written_two_ways_is_one_entry() {
    let _guard = CACHE_GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch("spelling");
    let folder = dir.join("projects");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("s.jsonl");
    fs::write(&path, launch("t1", "b1")).unwrap();
    let text = path.to_string_lossy().into_owned();
    let other = dir.join("projects/s.jsonl").to_string_lossy().into_owned();
    let doubled = text.replace("s.jsonl", "./s.jsonl");
    let reader = OpenShellsReader::new();
    reader.read(&text).unwrap();
    for spelled in [&other, &doubled] {
        assert_eq!(reader.cached(spelled).map(|open| open.len()), Some(1));
    }
    reader.retain(&HashSet::from([doubled.as_str()]));
    assert_eq!(reader.cached(&text).map(|open| open.len()), Some(1));
    reader.retain(&HashSet::new());
    assert_eq!(reader.cached(&text), None);
    let _ = fs::remove_dir_all(&dir);
}
