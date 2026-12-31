use super::super::upgrades::{Jobs, NotStarted, Outcome, FILE};
use super::*;
use crate::checks::files::MemFiles;
use crate::checks::{scan, NoSpawn};
use serde_json::{json, Value};
use std::path::PathBuf;

const P: &str = "p";
const S: &str = "card";

fn row(job: &str, state: &str, at: i64, on: &[&str]) -> Row {
    let holds: Vec<Value> = on
        .iter()
        .map(|id| json!({"job": id, "branch": branch(id), "head": head(id)}))
        .collect();
    let built = match state {
        "filled" | "landed" | "declined" => "done",
        _ => "failed",
    };
    let made = json!({
        "project": P,
        "job": job,
        "item": "format",
        "state": state,
        "before": "missing",
        "setup": S,
        "base": {"holds": holds},
        "builder": {
            "tool": "codex",
            "branch": branch(job),
            "folder": "w",
            "startedMs": at,
            "state": built,
            "head": head(job),
        },
        "updatedMs": at,
    });
    serde_json::from_value(made).unwrap()
}

fn branch(job: &str) -> String {
    format!("agent/{job}")
}

fn head(job: &str) -> String {
    format!("commit-{job}")
}

fn name(row: Option<&Row>) -> Option<&str> {
    row.map(|r| r.job.as_str())
}

fn retried(row: &mut Row) {
    let builder = row.builder.as_mut().unwrap();
    builder.head = Some("another".to_string());
    builder.branch = "agent/another".to_string();
}

#[test]
fn a_row_without_a_base_reads_as_before_and_writes_none() {
    let mut saved = serde_json::to_value(row("a", "filled", 1, &[])).unwrap();
    saved.as_object_mut().unwrap().remove("base");
    let old: Row = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(old.base, None);
    assert!(old.holds().is_empty());
    assert!(serde_json::to_value(&old).unwrap().get("base").is_none());
}

#[test]
fn the_last_ready_job_that_nothing_stands_on_is_built_on() {
    let rows = [
        row("a", "filled", 1, &[]),
        row("b", "failed", 2, &["a"]),
        row("c", "filled", 3, &["a"]),
    ];
    assert_eq!(name(to_build_on(&rows, P, S)), Some("c"));
    assert_eq!(name(to_build_on(&rows, P, "other")), None);
    assert_eq!(name(to_build_on(&rows, "q", S)), None);
    let same_time = [row("c", "filled", 1, &["d"]), row("d", "filled", 1, &[])];
    assert_eq!(name(to_build_on(&same_time, P, S)), Some("c"));
}

#[test]
fn nothing_is_built_on_work_that_was_put_off_or_done_again() {
    let mut again = row("b", "filled", 4, &["a"]);
    retried(&mut again);
    for b in [row("b", "declined", 2, &["a"]), again] {
        let done_again = b.state == JobState::Filled;
        let rows = [
            row("a", "filled", 1, &[]),
            b,
            row("c", "filled", 3, &["a", "b"]),
        ];
        let want = if done_again { "b" } else { "a" };
        assert_eq!(name(to_build_on(&rows, P, S)), Some(want));
        let said = also_holds(&rows, &rows[2]).unwrap();
        assert!(said.contains("agent/c") && said.contains(": b."), "{said}");
        assert_eq!(also_holds(&rows, &rows[0]), None);
        assert_eq!(name(Some(pull_row(&rows, &rows[2]))), Some("c"));
        let on: Vec<&str> = ready_on(&rows, &rows[2])
            .iter()
            .map(|r| r.job.as_str())
            .collect();
        assert_eq!(on, ["a", "c"]);
    }
}

#[test]
fn a_branch_with_put_off_work_is_named_when_there_is_no_other() {
    let rows = [
        row("a", "declined", 1, &[]),
        row("b", "filled", 2, &["a"]),
        row("c", "failed", 3, &["a", "b"]),
    ];
    assert_eq!(name(to_build_on(&rows, P, S)), None);
    assert_eq!(name(branch_row(&rows, P, S)), Some("b"));
    assert_eq!(name(Some(pull_row(&rows, &rows[2]))), Some("b"));
}

#[test]
fn a_job_opens_the_pull_of_the_last_branch_that_holds_it() {
    let rows = [
        row("a", "filled", 1, &[]),
        row("b", "filled", 2, &["a"]),
        row("alone", "filled", 3, &[]),
        row("d", "failed", 4, &["a", "b"]),
    ];
    let from = |at: usize| pull_row(&rows, &rows[at]).job.as_str();
    assert_eq!([from(0), from(1)], ["b", "b"]);
    assert_eq!([from(2), from(3)], ["alone", "alone"]);
    let mut by_hand = row("a", "filled", 1, &[]);
    by_hand.setup = None;
    let rows = [by_hand, row("b", "filled", 2, &["a"])];
    assert_eq!(pull_row(&rows, &rows[0]).job, "a");
}

#[test]
fn a_branch_a_setup_stands_on_is_known() {
    let mut again = row("a", "running", 5, &[]);
    retried(&mut again);
    let rows = [again, row("b", "failed", 2, &["a"])];
    for (branch, stands) in [
        ("agent/a", true),
        ("agent/b", false),
        ("agent/another", false),
    ] {
        assert_eq!(stood_on(&rows, P, branch), stands, "{branch}");
    }
    assert!(!stood_on(&rows, "q", "agent/a"));
    let mut done = row("a", "declined", 1, &[]);
    assert!(stood_on(std::slice::from_ref(&done), P, "agent/a"));
    done.setup = None;
    assert!(!stood_on(&[done], P, "agent/a"), "a job started alone");
}

const FMT: &str = "rust.rustfmt";
const POLICY: &str = "rust.cargo-deny";
const PIN: &str = "rust.toolchain-pin";

fn store(tag: &str, rows: &[Row]) -> Jobs {
    let name = format!("nl-setup-branch-{tag}-{}", std::process::id());
    let dir: PathBuf = crate::test_tmp::sweep_at_exit(std::env::temp_dir().join(name));
    let file = dir.join(FILE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, serde_json::to_vec(rows).unwrap()).unwrap();
    Jobs::new(&dir)
}

fn start(store: &Jobs, id: &str, setup: Option<&str>) -> Result<Row, NotStarted> {
    let mut builder = row(id, "failed", 9, &[]).builder.unwrap();
    builder.state = BuildState::Running;
    let plan = |row: &mut Row| {
        row.join(setup.map(str::to_string));
        builder
    };
    store.start_with(P, job(id).unwrap(), ItemState::Missing, 9, |_| false, plan)
}

#[test]
fn a_setup_starts_one_job_at_a_time() {
    let unread = |row: &mut Row| row.unread = serde_json::from_value(json!({})).unwrap();
    let mut to_read = row(FMT, "failed", 1, &[]);
    unread(&mut to_read);
    for busy in [row(FMT, "running", 1, &[]), to_read] {
        let kept = store("one-at-a-time", &[busy, row(PIN, "failed", 1, &[])]);
        let before = kept.rows(None);
        assert_eq!(start(&kept, POLICY, Some(S)), Err(NotStarted::Behind));
        assert_eq!(start(&kept, PIN, Some(S)), Err(NotStarted::Behind));
        assert_eq!(kept.rows(None), before, "nothing was written");
        assert!(start(&kept, POLICY, None).is_ok(), "a job alone");
        assert!(start(&kept, PIN, Some("another")).is_ok());
    }
}

#[test]
fn not_now_clears_the_same_number_from_the_setup_only() {
    let with = |id: &str, state: &str, number: u64, setup: Option<&str>| {
        let mut row = row(id, state, 1, &[]);
        row.builder.as_mut().unwrap().pull = Some(number);
        row.pull_url = Some(format!("pull/{number}"));
        row.setup = setup.map(str::to_string);
        row
    };
    let kept = store(
        "closed-pull",
        &[
            with(FMT, "filled", 77, Some(S)),
            with(POLICY, "filled", 77, Some(S)),
            with(PIN, "landed", 77, Some(S)),
            with("a", "filled", 78, Some(S)),
            with("b", "filled", 77, Some("another")),
            with("c", "filled", 77, None),
        ],
    );
    kept.decline(P, job(FMT).unwrap(), 9).unwrap();
    let pulls: Vec<(String, Option<u64>, bool)> = kept
        .rows(None)
        .into_iter()
        .map(|r| (r.job.clone(), r.pull(), r.pull_url.is_some()))
        .collect();
    for (id, number, linked) in pulls {
        let cleared = [FMT, POLICY].contains(&id.as_str());
        assert_eq!((number.is_none(), !linked), (cleared, cleared), "{id}");
    }
}

fn ends(store: &Jobs, id: &str, files: &[(&str, &str)]) -> Row {
    let after = Some(scan(P, &MemFiles::new(files), &NoSpawn));
    let outcome = Outcome {
        code: 0,
        head: Some("new".to_string()),
        error: None,
        after,
        unread: None,
    };
    store
        .finish(P, job(id).unwrap(), &branch(id), outcome, 10)
        .unwrap()
}

#[test]
fn a_job_is_ready_only_while_the_work_under_it_is_still_there() {
    const CARGO: (&str, &str) = ("Cargo.toml", "[package]\nname = \"a\"\n");
    const FORMAT: (&str, &str) = ("rustfmt.toml", "max_width = 100\n");
    const BANS: (&str, &str) = ("deny.toml", "[bans]\n");
    let running = || row(POLICY, "running", 2, &[FMT]);
    let kept = store("lost", &[row(FMT, "filled", 1, &[]), running()]);
    let lost = ends(&kept, POLICY, &[CARGO, BANS]);
    assert_eq!(lost.state, JobState::Unfilled);
    let built = lost.builder.unwrap();
    assert_eq!(built.state, BuildState::Failed);
    let said = t::settings::checks_upgrades_lost(FMT);
    assert_eq!(built.error, Some(said));

    let kept = store("not-lost", &[row(FMT, "filled", 1, &[]), running()]);
    let both = ends(&kept, POLICY, &[CARGO, BANS, FORMAT]);
    assert_eq!(both.state, JobState::Filled);

    let kept = store("put-off", &[row(FMT, "declined", 1, &[]), running()]);
    let without = ends(&kept, POLICY, &[CARGO, BANS]);
    assert_eq!(without.state, JobState::Filled);
}

#[test]
fn the_pulls_already_open_on_the_same_work_are_named_with_it() {
    let mut rows = vec![
        row("a", "filled", 1, &[]),
        row("b", "filled", 2, &["a"]),
        row("c", "landed", 3, &["a", "b"]),
        row("d", "filled", 4, &["a", "b", "c"]),
    ];
    for (at, number) in [(0, 77), (1, 77), (2, 70), (3, 80)] {
        rows[at].builder.as_mut().unwrap().pull = Some(number);
    }
    let open = open_pulls(&rows, &rows[3]);
    assert_eq!(open, BTreeMap::from([(77, vec!["a", "b"])]));
    assert!(open_pulls(&rows, &rows[0]).is_empty());
}

#[test]
fn a_branch_began_where_its_first_job_did() {
    let mut rows = vec![row("a", "filled", 1, &[]), row("b", "filled", 2, &["a"])];
    assert_eq!(began_at(&rows, &rows[1]), None);
    for (at, commit) in [(0, "project"), (1, "commit-a")] {
        rows[at].base.as_mut().unwrap().commit = Some(commit.to_string());
    }
    assert_eq!(began_at(&rows, &rows[1]), Some("project"));
    assert_eq!(began_at(&rows, &rows[0]), Some("project"));
}

#[test]
fn a_job_that_left_its_setup_is_alone_until_another_claims_it() {
    let mut left = row(FMT, "failed", 1, &[]);
    let saved = serde_json::to_value(&left).unwrap();
    assert!(saved.get("alone").is_none(), "{saved}");
    left.leave_setup();
    left.leave_setup();
    assert_eq!((left.setup.clone(), left.alone), (None, true));
    let kept = store("alone", &[left, row(PIN, "asked", 1, &[])]);
    kept.claim(P, FMT, "another").unwrap();
    let claimed = kept.get(P, FMT).unwrap();
    assert_eq!(
        (claimed.setup.as_deref(), claimed.alone),
        (Some("another"), false)
    );
    for id in [FMT, PIN, POLICY] {
        kept.queued(P, id).unwrap();
    }
    assert_eq!(kept.get(P, FMT), Some(claimed));
    assert_eq!(kept.get(P, PIN).unwrap().state, JobState::Unfilled);
    assert_eq!(kept.get(P, POLICY), None);
}
