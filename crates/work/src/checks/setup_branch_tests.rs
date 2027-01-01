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

fn on_pull(id: &str, state: &str, number: u64) -> Row {
    let mut row = row(id, state, 1, &[]);
    row.builder.as_mut().unwrap().pull = Some(number);
    row.pull_url = Some(format!("pull/{number}"));
    row
}

fn states(store: &Jobs) -> Vec<(String, JobState)> {
    let rows = store.rows(None).into_iter();
    rows.map(|r| (r.job, r.state)).collect()
}

#[test]
fn not_now_puts_off_every_job_of_the_pull_and_keeps_its_number() {
    let mut elsewhere = on_pull("d", "filled", 77);
    elsewhere.project = "q".to_string();
    let kept = store(
        "closed-pull",
        &[
            on_pull(FMT, "filled", 77),
            on_pull(POLICY, "filled", 77),
            on_pull(PIN, "landed", 77),
            on_pull("a", "filled", 78),
            row("b", "filled", 1, &[]),
            elsewhere,
        ],
    );
    let before = kept.rows(None);
    let (pressed, with_it) = kept.decline(P, job(FMT).unwrap(), 9).unwrap();
    assert_eq!(
        (pressed.job.as_str(), pressed.state),
        (FMT, JobState::Declined)
    );
    assert_eq!(with_it, [POLICY]);
    for (was, is) in before.iter().zip(kept.rows(None)) {
        let put_off = [FMT, POLICY].contains(&is.job.as_str());
        let want = if put_off {
            JobState::Declined
        } else {
            was.state
        };
        assert_eq!(is.state, want, "{}", is.job);
        assert_eq!((is.pull(), &is.pull_url), (was.pull(), &was.pull_url));
    }
    for id in [FMT, POLICY] {
        let (_, with_it) = kept.decline(P, job(id).unwrap(), 10).unwrap();
        assert!(with_it.is_empty(), "{id}: {with_it:?}");
    }
}

#[test]
fn a_pull_that_lands_after_not_now_lands_its_jobs() {
    let kept = store(
        "landed-anyway",
        &[
            on_pull(FMT, "filled", 77),
            on_pull(POLICY, "filled", 77),
            on_pull(PIN, "filled", 77),
        ],
    );
    kept.decline(P, job(FMT).unwrap(), 9).unwrap();
    kept.ask(P, job(POLICY).unwrap(), ItemState::Missing, 10)
        .unwrap();
    let again = start(&kept, PIN, Some(S)).unwrap();
    assert_eq!((again.pull(), again.pull_url), (None, None));
    let by_head = kept.landed(&|_| true, &[(5, head(FMT))], 11).unwrap();
    assert!(by_head.is_empty(), "{by_head:?}");
    let landed = kept
        .landed(&|_| true, &[(77, "elsewhere".to_string())], 12)
        .unwrap();
    assert_eq!(landed.len(), 2);
    let want = [
        (POLICY, JobState::Landed),
        (FMT, JobState::Landed),
        (PIN, JobState::Running),
    ];
    assert_eq!(
        states(&kept),
        want.map(|(id, state)| (id.to_string(), state))
    );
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
fn an_earlier_item_that_a_new_package_lacks_is_still_held() {
    const PROPERTY: &str = "rust.proptest-for-parsers";
    let files = [
        ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
        (
            "crates/a/Cargo.toml",
            "[package]\nname = \"a\"\n[dev-dependencies]\nproptest = \"1\"\n",
        ),
        ("crates/a/src/lib.rs", ""),
        ("crates/b/Cargo.toml", "[package]\nname = \"b\"\n"),
        ("crates/b/src/lib.rs", ""),
        ("deny.toml", "[bans]\n"),
    ];
    let after = scan(P, &MemFiles::new(&files), &NoSpawn);
    let earlier = item_state(job(PROPERTY).unwrap(), &after);
    assert_eq!(earlier, ItemState::Partial);
    let running = row(POLICY, "running", 2, &[PROPERTY]);
    let kept = store("partial", &[row(PROPERTY, "filled", 1, &[]), running]);
    let ended = ends(&kept, POLICY, &files);
    assert_eq!(ended.state, JobState::Filled, "{:?}", ended.builder);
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

#[test]
fn put_off_work_lands_with_the_later_pull_that_holds_it() {
    let mut later = row(POLICY, "filled", 2, &[FMT]);
    later.builder.as_mut().unwrap().pull = Some(78);
    let kept = store("landed-later", &[on_pull(FMT, "filled", 77), later]);
    kept.decline(P, job(FMT).unwrap(), 9).unwrap();
    let landed = kept
        .landed(&|_| true, &[(78, "elsewhere".to_string())], 10)
        .unwrap();
    assert_eq!(landed.len(), 2);
    assert!(states(&kept)
        .iter()
        .all(|(_, state)| *state == JobState::Landed));
}

#[test]
fn work_that_lands_with_another_pull_links_to_that_one() {
    for link in [Some("pull/78"), None] {
        let mut later = row(POLICY, "filled", 2, &[FMT]);
        later.builder.as_mut().unwrap().pull = Some(78);
        later.pull_url = link.map(str::to_string);
        let same = on_pull(PIN, "filled", 78);
        let rows = match link {
            Some(_) => vec![on_pull(FMT, "filled", 77), later],
            None => vec![
                on_pull(FMT, "filled", 77),
                later,
                on_pull("a", "filled", 79),
            ],
        };
        let kept = store("landed-link", &rows);
        kept.landed(&|_| true, &[(78, "elsewhere".to_string())], 10)
            .unwrap();
        let first = kept.get(P, FMT).unwrap();
        assert_eq!(first.pull(), Some(78));
        assert_eq!(first.pull_url.as_deref(), link, "never the link of 77");
        let kept = store("landed-own-link", std::slice::from_ref(&same));
        kept.landed(&|_| true, &[(78, "elsewhere".to_string())], 10)
            .unwrap();
        assert_eq!(kept.get(P, PIN).unwrap().pull_url, same.pull_url);
    }
}
