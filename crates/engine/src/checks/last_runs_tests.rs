use super::*;
use crate::checks::runner::StepResult;

fn tempdir(name: &str) -> std::path::PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-runs-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    dir
}

fn run(at: &str, verdict: &str) -> LastRun {
    LastRun {
        at: at.to_string(),
        hash: "h".to_string(),
        verdict: verdict.to_string(),
        ms: 1200,
        sandboxed: true,
        steps: vec![StepRun {
            id: "test".to_string(),
            verdict: verdict.to_string(),
            ms: 1100,
        }],
    }
}

#[test]
fn a_run_survives_a_new_store() {
    let dir = tempdir("t0");
    LastRuns::new(dir.as_path())
        .put("/p", "fast", run("2026-12-10T01:00:00Z", "pass"))
        .unwrap();
    let again = LastRuns::new(dir.as_path());
    assert_eq!(
        again.get("/p", "fast"),
        Some(run("2026-12-10T01:00:00Z", "pass"))
    );
    assert_eq!(again.get("/p", "full"), None);
    assert_eq!(again.get("/q", "fast"), None);
}

#[test]
fn a_new_run_replaces_the_last_one_of_its_set_only() {
    let dir = tempdir("t1");
    let runs = LastRuns::new(dir.as_path());
    runs.put("/p", "fast", run("2026-12-10T01:00:00Z", "pass"))
        .unwrap();
    runs.put("/p", "full", run("2026-12-10T02:00:00Z", "fail"))
        .unwrap();
    runs.put("/p", "fast", run("2026-12-10T03:00:00Z", "fail"))
        .unwrap();
    let all = runs.all("/p");
    assert_eq!(all.len(), 2);
    assert_eq!(all["fast"].at, "2026-12-10T03:00:00Z");
    assert_eq!(all["full"].verdict, "fail");
}

#[test]
fn each_project_has_its_own_small_file() {
    let dir = tempdir("t2");
    let runs = LastRuns::new(dir.as_path());
    runs.put("/p", "fast", run("2026-12-10T01:00:00Z", "pass"))
        .unwrap();
    runs.put("/q", "fast", run("2026-12-10T01:00:00Z", "fail"))
        .unwrap();
    assert_ne!(runs.file_for("/p"), runs.file_for("/q"));
    assert!(runs.file_for("/p").starts_with(dir.as_path().join(DIR)));
    assert_eq!(
        runs.get("/q", "fast").map(|r| r.verdict),
        Some("fail".to_string())
    );
}

#[test]
fn a_broken_or_foreign_file_reads_as_empty() {
    let dir = tempdir("t3");
    let runs = LastRuns::new(dir.as_path());
    std::fs::create_dir_all(dir.as_path().join(DIR)).unwrap();
    std::fs::write(runs.file_for("/p"), b"{not json").unwrap();
    assert_eq!(runs.get("/p", "fast"), None);
    let foreign = ProjectRuns {
        project: "/other".to_string(),
        sets: [("fast".to_string(), run("x", "pass"))]
            .into_iter()
            .collect(),
    };
    std::fs::write(runs.file_for("/p"), serde_json::to_vec(&foreign).unwrap()).unwrap();
    assert_eq!(runs.get("/p", "fast"), None);
    runs.put("/p", "fast", run("2026-12-10T01:00:00Z", "pass"))
        .unwrap();
    assert!(runs.get("/p", "fast").is_some());
}

#[test]
fn the_store_keeps_at_most_max_sets_dropping_the_oldest() {
    let dir = tempdir("t4");
    let runs = LastRuns::new(dir.as_path());
    for i in 0..(MAX_SETS + 3) {
        let at = format!("2026-12-10T00:{i:02}:00Z");
        runs.put("/p", &format!("s{i:02}"), run(&at, "pass"))
            .unwrap();
    }
    let all = runs.all("/p");
    assert_eq!(all.len(), MAX_SETS);
    assert!(!all.contains_key("s00"));
    assert!(all.contains_key(&format!("s{:02}", MAX_SETS + 2)));
}

fn big(at: &str, steps: usize) -> LastRun {
    LastRun {
        steps: (0..steps)
            .map(|i| StepRun {
                id: format!("{}-{i}", "s".repeat(120)),
                verdict: "pass".to_string(),
                ms: 1,
            })
            .collect(),
        ..run(at, "pass")
    }
}

#[test]
fn the_file_stays_under_max_bytes_keeping_the_newest_run() {
    let dir = tempdir("t5");
    let runs = LastRuns::new(dir.as_path());
    for i in 0..20 {
        let at = format!("2026-12-10T00:{i:02}:00Z");
        runs.put("/p", &format!("s{i:02}"), big(&at, 150)).unwrap();
        let len = std::fs::metadata(runs.file_for("/p")).unwrap().len();
        assert!(len <= MAX_BYTES, "{len}");
    }
    let newest = runs.get("/p", "s19").unwrap();
    assert!(!newest.steps.is_empty());
    assert!(!runs.all("/p").contains_key("s00"));
}

#[test]
fn one_huge_run_is_cut_to_fit() {
    let dir = tempdir("t6");
    let runs = LastRuns::new(dir.as_path());
    let mut huge = big("2026-12-10T00:00:00Z", 1000);
    huge.steps[0].id = "x".repeat(10_000);
    runs.put("/p", "fast", huge).unwrap();
    let len = std::fs::metadata(runs.file_for("/p")).unwrap().len();
    assert!(len <= MAX_BYTES, "{len}");
    let kept = runs.get("/p", "fast").unwrap();
    assert!(kept.steps.len() <= MAX_STEPS);
    assert!(kept.steps[0].id.len() <= MAX_ID);
}

#[test]
fn a_file_over_the_cap_still_reads_and_a_put_keeps_the_others() {
    let dir = tempdir("t7");
    let runs = LastRuns::new(dir.as_path());
    let old = ProjectRuns {
        project: "/p".to_string(),
        sets: [
            ("a".to_string(), run("2026-12-10T00:01:00Z", "pass")),
            ("b".to_string(), run("2026-12-10T00:02:00Z", "fail")),
        ]
        .into_iter()
        .collect(),
    };
    let mut text = serde_json::to_vec(&old).unwrap();
    text.extend(std::iter::repeat_n(b' ', MAX_BYTES as usize + 10));
    std::fs::create_dir_all(dir.as_path().join(DIR)).unwrap();
    std::fs::write(runs.file_for("/p"), text).unwrap();
    assert!(runs.get("/p", "a").is_some());
    runs.put("/p", "c", run("2026-12-10T00:03:00Z", "pass"))
        .unwrap();
    let all = runs.all("/p");
    assert!(all.contains_key("a") && all.contains_key("b") && all.contains_key("c"));
    assert!(std::fs::metadata(runs.file_for("/p")).unwrap().len() <= MAX_BYTES);
}

#[test]
fn an_unreadable_file_is_set_aside_not_wiped() {
    let dir = tempdir("t8");
    let runs = LastRuns::new(dir.as_path());
    std::fs::create_dir_all(dir.as_path().join(DIR)).unwrap();
    std::fs::write(runs.file_for("/p"), b"{not json").unwrap();
    runs.put("/p", "fast", run("2026-12-10T01:00:00Z", "pass"))
        .unwrap();
    let aside = runs.file_for("/p").with_extension("json.bad");
    assert_eq!(std::fs::read(aside).unwrap(), b"{not json");
}

#[test]
fn a_run_result_keeps_only_the_summary() {
    let result = RunResult {
        set: "fast".to_string(),
        verdict: Verdict::Fail,
        ms: 900,
        sandboxed: true,
        network: false,
        steps: vec![StepResult {
            id: "lint".to_string(),
            layer: None,
            verdict: Verdict::Timeout,
            exit: None,
            ms: 800,
            output: "lots of output".to_string(),
            output_cut: false,
        }],
    };
    let last = LastRun::of("2026-12-10T00:00:00Z", "h1", &result);
    assert_eq!(last.verdict, "fail");
    assert_eq!(last.steps[0].verdict, "timeout");
    assert_eq!(last.hash, "h1");
    let text = serde_json::to_string(&last).unwrap();
    assert!(!text.contains("lots of output"));
}
