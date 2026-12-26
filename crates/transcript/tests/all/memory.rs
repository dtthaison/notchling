pub mod fixture;
pub mod heap;
pub mod rollouts;

use fixture::{append, size_of_session, write_session, Folder};
use heap::live_mb;
use notchling_transcript::transcript::conversation::{self, Parser};
use notchling_transcript::transcript::snapshot;
use std::process::Command;
use std::time::Instant;

#[global_allocator]
static MEMORY: heap::Counting = heap::Counting;

fn timed<T>(run: impl FnOnce() -> T) -> (T, f64) {
    let start = Instant::now();
    let value = run();
    (value, start.elapsed().as_secs_f64() * 1000.0)
}

const LONG_SESSIONS: usize = 24;

const HELD_MB: f64 = 47.0;

const ALONE: &str = "NL_COUNT_THE_HEAP_ALONE";

pub fn in_a_process_of_its_own(this: &str) -> bool {
    if std::env::var_os(ALONE).is_some() {
        return true;
    }
    let ran = Command::new(std::env::current_exe().expect("this test binary"))
        .args(["--exact", this, "--nocapture"])
        .env(ALONE, "1")
        .output()
        .expect("run it in a process of its own");
    let said = [ran.stdout, ran.stderr].map(|out| String::from_utf8_lossy(&out).into_owned());
    let said = said.join("\n");
    assert!(ran.status.success() && said.contains("1 passed"), "{said}");
    false
}

#[test]
fn many_long_sessions_stay_under_the_heap_budget_and_read_the_same_again() {
    let this = "memory::many_long_sessions_stay_under_the_heap_budget_and_read_the_same_again";
    if !in_a_process_of_its_own(this) {
        return;
    }
    let folder = Folder::new("budget");
    let paths: Vec<String> = (0..LONG_SESSIONS)
        .map(|n| write_session(&folder.0, &format!("s{n:02}"), 4_200_000))
        .collect();
    let first = conversation::read(&paths[0]);
    let before = live_mb();
    for path in &paths {
        drop(conversation::read_shared(path));
    }
    let held = live_mb() - before;
    assert!(
        held < HELD_MB,
        "{LONG_SESSIONS} long sessions hold {held:.1} MB of heap, the limit is {HELD_MB} MB"
    );
    assert!(
        conversation::read(&paths[0]) == first,
        "a session read again shows what it showed before"
    );
}

#[test]
#[ignore = "writes about 300 MB to the temp folder and prints a table; run it by hand in release"]
fn what_sixty_sessions_cost() {
    let folder = Folder::new("table");
    let paths: Vec<String> = (0..60)
        .map(|n| write_session(&folder.0, &format!("s{n:02}"), size_of_session(n)))
        .collect();

    let before = live_mb();
    let mut parser = Parser::new();
    let text = std::fs::read(&paths[3]).expect("read");
    let from = text.len() - 4_000_000;
    let from = from
        + text[from..]
            .iter()
            .position(|b| *b == b'\n')
            .expect("a line")
        + 1;
    for line in text[from..]
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
    {
        parser.consume(line);
    }
    drop(text);
    let parsed = live_mb();
    let shown = parser.conversation();
    println!(
        "memory: one 4 MB tail: parser {:.2} MB, conversation {:.2} MB, {} items",
        parsed - before,
        live_mb() - parsed,
        shown.items.len()
    );
    drop((parser, shown));

    let before = live_mb();
    for (n, path) in paths.iter().enumerate() {
        drop(conversation::read_shared(path));
        if [1, 3, 10, 20, 30, 40, 60].contains(&(n + 1)) {
            println!(
                "memory: {} sessions opened: {:.1} MB",
                n + 1,
                live_mb() - before
            );
        }
    }
    let before = live_mb();
    for path in &paths {
        drop(snapshot::read(path));
    }
    println!("memory: 60 snapshots: {:.1} MB", live_mb() - before);

    for (n, path) in [0, 1, 3, 4].map(|n| (n, &paths[n])) {
        let (_, fresh) = timed(|| conversation::read_shared(path));
        let (_, again) = timed(|| conversation::read_shared(path));
        append(path, n);
        let (_, grown) = timed(|| conversation::read_shared(path));
        println!("memory: session {n}: evicted {fresh:.1} ms, unchanged {again:.3} ms, grown {grown:.1} ms");
    }
    for (n, path) in [59, 45, 40].map(|n| (n, &paths[n])) {
        let (_, again) = timed(|| conversation::read_shared(path));
        append(path, n);
        let (_, grown) = timed(|| conversation::read_shared(path));
        println!("memory: session {n}, visited a while ago: unchanged {again:.3} ms, grown {grown:.1} ms");
    }
}
