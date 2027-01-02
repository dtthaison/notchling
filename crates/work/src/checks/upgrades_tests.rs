use super::*;
use crate::checks::files::MemFiles;
use crate::checks::{scan, NoSpawn};

const T0: i64 = 1_800_000_000_000;

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-upgrades-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    dir
}

fn rust_repo() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "Cargo.toml",
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\n[lints.rust]\nunsafe_code = \"forbid\"\n",
        ),
        ("Cargo.lock", "version = 3\n"),
        ("src/lib.rs", "pub fn a() {}\n#[cfg(test)]\nmod t { #[test] fn a() {} }\n"),
        (
            ".github/workflows/ci.yml",
            "on:\n  pull_request:\njobs:\n  t:\n    steps:\n      - run: cargo clippy --locked\n",
        ),
    ]
}

fn card_of(files: &[(&str, &str)]) -> Scorecard {
    scan("/p", &MemFiles::new(files), &NoSpawn)
}

fn job_of(id: &str, stack: &str, item: &str) -> Job {
    Job {
        id: id.to_string(),
        stack: stack.to_string(),
        item: item.to_string(),
        size: "S".to_string(),
        rev: 1,
        brief: "Do it in {project}.".to_string(),
        accept: vec!["it passes".to_string()],
    }
}

fn builder(branch: &str) -> Builder {
    Builder {
        tool: "codex".to_string(),
        branch: branch.to_string(),
        folder: "/tmp/w".to_string(),
        started_ms: T0,
        state: BuildState::Running,
        model: None,
        code: None,
        error: None,
        head: None,
        pull: None,
    }
}

#[test]
fn the_shipped_catalogue_passes_its_schema_check() {
    let catalogue = parse(RAW).unwrap_or_else(|e| panic!("catalogue: {e}"));
    assert_eq!(catalogue.version, VERSION);
    assert_eq!(jobs().len(), catalogue.jobs.len());
}

#[test]
fn every_stack_has_jobs() {
    for stack in Stack::ALL {
        assert!(
            jobs().iter().any(|j| j.stack == stack.id()),
            "no job for {}",
            stack.id()
        );
    }
    assert!(jobs().iter().any(|j| j.stack == ANY));
}

#[test]
fn every_jobs_precondition_maps_to_a_detector() {
    for job in jobs() {
        assert!(
            has_detector(job),
            "{} has no detector for {}",
            job.id,
            job.item
        );
        let def = item_def(&job.item).unwrap_or_else(|| panic!("{} item", job.id));
        assert_eq!(def.id, job.item);
    }
}

#[test]
fn no_brief_asks_the_builder_for_a_commit() {
    let ours = "Leave the change in the folder; Notchling commits it";
    for job in jobs() {
        let text = brief(job, "shop", &[], None);
        assert!(text.contains(ours), "{}: {text}", job.id);
        let rest = text.replace(ours, "");
        assert!(
            !rest.to_lowercase().contains("commit"),
            "{}: {rest}",
            job.id
        );
    }
}

#[test]
fn schema_check_names_each_fault() {
    let bad = Catalogue {
        version: 2,
        jobs: vec![
            job_of("rust.x", "rust", "no-such-item"),
            job_of("rust.x", "cobol", "lint"),
            job_of("Bad Id", "rust", "lint"),
            job_of("any.later", "any", "fast-loop"),
            Job {
                size: "XL".to_string(),
                rev: 0,
                brief: "no placeholder".to_string(),
                accept: Vec::new(),
                ..job_of("go.y", "go", "lint")
            },
        ],
    };
    let errors = validate(&bad).join("\n");
    for needle in [
        "version is 2",
        "unknown item no-such-item",
        "listed twice",
        "unknown stack cobol",
        "not family.name",
        "no detector finds fast-loop",
        "size XL",
        "rev starts at 1",
        "names {project}",
        "no acceptance checks",
    ] {
        assert!(errors.contains(needle), "missing {needle} in {errors}");
    }
}

#[test]
fn unknown_keys_do_not_parse() {
    let text = r#"{"version":1,"jobs":[{"id":"rust.a","stack":"rust","item":"lint","size":"S","brief":"{project}","accept":["x"],"run":"rm"}]}"#;
    assert!(parse(text).is_err());
}

#[test]
fn jobs_fit_only_missing_or_partial_items_of_the_projects_stacks() {
    let card = card_of(&rust_repo());
    let ids: Vec<&str> = fitting(&card).iter().map(|j| j.id.as_str()).collect();
    assert!(ids.contains(&"rust.cargo-deny"), "{ids:?}");
    assert!(ids.contains(&"rust.rustfmt"), "{ids:?}");
    assert!(!ids.contains(&"rust.clippy-deny"), "{ids:?}");
    assert!(!ids
        .iter()
        .any(|id| id.starts_with("ts.") || id.starts_with("go.")));
    assert!(!ids.contains(&"ci.run-full-set"), "{ids:?}");
}

#[test]
fn packages_list_only_the_ones_missing_the_item() {
    let card = card_of(&rust_repo());
    let deny = job("rust.cargo-deny").unwrap_or_else(|| panic!("job"));
    assert_eq!(packages_for(deny, &card), vec![".".to_string()]);
}

#[test]
fn done_only_when_the_item_flips_with_a_fake_builder() {
    let deny = job("rust.cargo-deny").unwrap_or_else(|| panic!("job"));
    let before_card = card_of(&rust_repo());
    let before = item_state(deny, &before_card);
    assert_eq!(before, ItemState::Missing);

    let fake_builder = |extra: &[(&'static str, &'static str)], code: i32| {
        let mut files = rust_repo();
        files.extend_from_slice(extra);
        let mut row = Row {
            project: "/p".to_string(),
            job: deny.id.clone(),
            item: deny.item.clone(),
            state: JobState::Running,
            before,
            after: None,
            card: None,
            builder: Some(builder("agent/checks-rust-cargo-deny")),
            error: None,
            pull_url: None,
            changed_sets: Vec::new(),
            unread: None,
            setup: None,
            base: None,
            also: Vec::new(),
            alone: false,
            updated_ms: T0,
        };
        settle(
            &mut row,
            deny,
            Outcome {
                code,
                head: Some("a".repeat(40)),
                error: (code != 0).then(|| "exit 1".to_string()),
                after: Some(card_of(&files)),
                unread: None,
            },
            T0 + 1,
        );
        row
    };

    let idle = fake_builder(&[("README.md", "hi")], 0);
    assert_eq!(idle.state, JobState::Unfilled);
    assert_eq!(idle.after, Some(ItemState::Missing));
    assert_eq!(
        idle.builder.as_ref().map(|b| b.state),
        Some(BuildState::Failed)
    );

    let filled = fake_builder(&[("deny.toml", "[bans]\n")], 0);
    assert_eq!(filled.state, JobState::Filled);
    assert_eq!(filled.after, Some(ItemState::Present));
    assert_eq!(
        filled.builder.as_ref().map(|b| b.state),
        Some(BuildState::Done)
    );

    let crashed = fake_builder(&[("deny.toml", "[bans]\n")], 1);
    assert_eq!(crashed.state, JobState::Failed);

    let mut no_scan = idle.clone();
    settle(
        &mut no_scan,
        deny,
        Outcome {
            code: 0,
            head: None,
            error: None,
            after: None,
            unread: None,
        },
        T0 + 2,
    );
    assert_eq!(no_scan.state, JobState::Unfilled);
}

#[test]
fn an_item_already_present_never_counts_as_flipped() {
    let clippy = job("rust.clippy-deny").unwrap_or_else(|| panic!("job"));
    let card = card_of(&rust_repo());
    assert!(!flipped(ItemState::Present, clippy, &card));
    assert!(flipped(ItemState::Partial, clippy, &card));
}

#[test]
fn the_store_runs_one_builder_per_job_and_marks_landed_heads() {
    let dir = temp("store");
    let store = Jobs::new(&dir);
    let deny = job("rust.cargo-deny").unwrap_or_else(|| panic!("job"));
    let branch = branch_for(&deny.id);
    assert_eq!(branch, "agent/checks-rust-cargo-deny");
    let row = store
        .start_with(
            "/p",
            deny,
            ItemState::Missing,
            T0,
            |_| false,
            |_| builder(&branch),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(row.state, JobState::Running);
    assert!(store
        .start_with(
            "/p",
            deny,
            ItemState::Missing,
            T0,
            |_| false,
            |_| builder(&branch)
        )
        .is_err());
    assert!(store
        .finish(
            "/p",
            deny,
            "agent/other",
            Outcome {
                code: 0,
                head: None,
                error: None,
                after: None,
                unread: None,
            },
            T0
        )
        .is_err());
    let mut files = rust_repo();
    files.push(("deny.toml", "[bans]\n"));
    let head = "b".repeat(40);
    let row = store
        .finish(
            "/p",
            deny,
            &branch,
            Outcome {
                code: 0,
                head: Some(head.clone()),
                error: None,
                after: Some(card_of(&files)),
                unread: None,
            },
            T0 + 5,
        )
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(row.state, JobState::Filled);
    let other = store
        .landed(&|p| p == "/q", &[(7, head[..7].to_string())], T0 + 6)
        .unwrap_or_default();
    assert!(other.is_empty());
    let landed = store
        .landed(&|p| p == "/p", &[(7, head[..7].to_string())], T0 + 6)
        .unwrap_or_default();
    assert_eq!(landed.len(), 1);
    assert_eq!(landed[0].state, JobState::Landed);
    assert_eq!(landed[0].builder.as_ref().and_then(|b| b.pull), Some(7));
    assert!(store
        .start_with(
            "/p",
            deny,
            ItemState::Missing,
            T0 + 7,
            |_| false,
            |_| builder("again")
        )
        .is_err());
    assert!(store.ask("/p", deny, ItemState::Missing, T0 + 7).is_err());
    assert!(store.decline("/p", deny, T0 + 7).is_err());
    let row = store.get("/p", &deny.id).unwrap_or_else(|| panic!("row"));
    assert_eq!(row.state, JobState::Landed);
    assert_eq!(row.builder.as_ref().and_then(|b| b.pull), Some(7));
}

#[test]
fn a_start_tells_a_refusal_from_a_store_that_failed() {
    let dir = temp("not-started");
    let store = Jobs::new(&dir);
    let deny = job("rust.cargo-deny").unwrap_or_else(|| panic!("job"));
    let start = |put_off: bool| {
        let plan = |_: &mut Row| builder("b");
        store.start_with("/p", deny, ItemState::Missing, T0, |_| put_off, plan)
    };
    let refused = |got: Result<Row, NotStarted>| matches!(got, Err(NotStarted::Refused(_)));
    store.decline("/p", deny, T0).unwrap();
    assert!(refused(start(true)));
    let row = store.get("/p", &deny.id).unwrap();
    assert_eq!((row.state, row.builder), (JobState::Declined, None));
    assert_eq!(start(false).unwrap().state, JobState::Running);
    assert!(refused(start(false)));
    std::fs::write(dir.join(FILE), "[{").unwrap();
    assert!(matches!(start(false), Err(NotStarted::Store(_))));
}

#[test]
fn a_start_is_undone_only_while_its_own_builder_runs() {
    let store = Jobs::new(&temp("undo-start"));
    let deny = job("rust.cargo-deny").unwrap_or_else(|| panic!("job"));
    let start = |branch: &str| {
        let plan = |_: &mut Row| builder(branch);
        let started = store.start_with("p", deny, ItemState::Missing, T0, |_| false, plan);
        started.unwrap_or_else(|_| panic!("started"));
    };
    let undo = |branch: &str, before| store.undo_start("p", deny, branch, before);
    start("b");
    assert!(undo("another", None).is_err());
    assert_eq!(undo("b", None), Ok(()));
    assert_eq!(store.get("p", &deny.id), None);

    let before = store.refuse("p", deny, "no", T0).unwrap();
    start("b2");
    assert_eq!(undo("b2", Some(before.clone())), Ok(()));
    assert_eq!(store.get("p", &deny.id), Some(before));
    assert!(undo("b2", None).is_err(), "nothing runs");
}

#[test]
fn a_commit_that_was_not_read_waits_for_its_judgement() {
    let dir = temp("unread");
    let store = Jobs::new(&dir);
    let deny = job("rust.cargo-deny").unwrap_or_else(|| panic!("job"));
    let start = |store: &Jobs, branch: &str| {
        store
            .start_with(
                "/p",
                deny,
                ItemState::Missing,
                T0,
                |_| false,
                |_| builder(branch),
            )
            .unwrap_or_else(|e| panic!("{e}"))
    };
    let unread = || Outcome {
        code: 0,
        head: Some("c".repeat(40)),
        error: Some("not read".to_string()),
        after: None,
        unread: Some(Unread { base: None }),
    };
    let filled = || {
        let mut files = rust_repo();
        files.push(("deny.toml", "[bans]\n"));
        Outcome {
            error: None,
            after: Some(card_of(&files)),
            unread: None,
            ..unread()
        }
    };
    start(&store, "b");
    assert!(store.judged("/p", deny, "b", filled(), T0 + 1).is_err());
    let row = store
        .finish("/p", deny, "b", unread(), T0 + 1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(row.state, JobState::Failed);
    assert_eq!(row.error.as_deref(), Some("not read"));
    assert_eq!(
        store.ask("/p", deny, ItemState::Missing, T0 + 2),
        Err("not read".to_string())
    );
    assert_eq!(store.stop_running("restarted"), Ok(0));
    assert!(store.judged("/p", deny, "other", filled(), T0 + 2).is_err());
    let row = store
        .judged("/p", deny, "b", filled(), T0 + 2)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((row.state, row.error), (JobState::Filled, None));

    let dir = temp("unread-again");
    let store = Jobs::new(&dir);
    start(&store, "b");
    store
        .finish("/p", deny, "b", unread(), T0 + 1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(start(&store, "b2").unread, None);
    assert_eq!(store.stop_running("restarted"), Ok(1));
    assert!(store.judged("/p", deny, "b2", filled(), T0 + 2).is_err());
    start(&store, "b3");
    store
        .finish("/p", deny, "b3", unread(), T0 + 3)
        .unwrap_or_else(|e| panic!("{e}"));
    let (row, _) = store
        .decline("/p", deny, T0 + 4)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((row.state, row.unread), (JobState::Declined, None));
    assert!(store.judged("/p", deny, "b3", filled(), T0 + 5).is_err());
}

#[test]
fn a_ready_job_is_put_aside_unless_it_runs_or_its_pull_request_is_open() {
    let store = Jobs::new(&temp("aside"));
    let deny = job("rust.cargo-deny").unwrap();
    let be = |state: JobState, unread: Option<Unread>, pull: Option<u64>| {
        let put = store.put("p", deny, |row| {
            row.state = state;
            row.unread = unread;
            row.builder = Some(Builder {
                pull,
                ..builder("b")
            });
            Ok(())
        });
        put.unwrap();
    };
    let aside = || {
        let rows = store.put_aside(&["p".to_string()], deny, T0 + 1);
        rows.map(|mut rows| rows.remove(0))
    };
    be(JobState::Running, None, None);
    assert!(aside().is_err());
    be(JobState::Failed, Some(Unread { base: None }), None);
    assert!(aside().is_err());
    assert!(store.get("p", &deny.id).unwrap().to_judge());
    be(JobState::Filled, None, Some(7));
    assert!(aside().is_err());
    let kept = store.get("p", &deny.id).unwrap();
    assert_eq!(kept.state, JobState::Filled);
    be(JobState::Filled, None, None);
    let row = aside().unwrap();
    assert_eq!((row.state, row.updated_ms), (JobState::Declined, T0 + 1));
    assert_eq!(row.builder.unwrap().branch, "b");
    be(JobState::Landed, None, Some(7));
    assert_eq!(aside().unwrap().state, JobState::Landed);
}

#[test]
fn a_job_is_put_aside_in_every_folder_or_in_none() {
    let store = Jobs::new(&temp("aside-all"));
    let deny = job("rust.cargo-deny").unwrap();
    let be = |project: &str, state: JobState| {
        let put = store.put(project, deny, |row| {
            row.state = state;
            Ok(())
        });
        put.unwrap();
    };
    let folders = ["a".to_string(), "b".to_string()];
    let states = || {
        let state = |project: &String| store.get(project, &deny.id).unwrap().state;
        folders.each_ref().map(state)
    };
    be("a", JobState::Filled);
    be("b", JobState::Running);
    assert!(store.put_aside(&folders, deny, T0 + 1).is_err());
    assert_eq!(states(), [JobState::Filled, JobState::Running]);
    be("b", JobState::Filled);
    store.put_aside(&folders, deny, T0 + 1).unwrap();
    assert_eq!(states(), [JobState::Declined; 2]);
}

#[test]
fn a_filled_job_is_not_started_again_or_put_off() {
    let dir = temp("filled");
    let store = Jobs::new(&dir);
    let deny = job("rust.cargo-deny").unwrap_or_else(|| panic!("job"));
    store
        .start_with(
            "/p",
            deny,
            ItemState::Missing,
            T0,
            |_| false,
            |_| builder("b"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let mut files = rust_repo();
    files.push(("deny.toml", "[bans]\n"));
    let outcome = Outcome {
        code: 0,
        head: Some("c".repeat(40)),
        error: None,
        after: Some(card_of(&files)),
        unread: None,
    };
    let row = store
        .finish("/p", deny, "b", outcome, T0 + 1)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(row.state, JobState::Filled);
    assert!(store
        .start_with(
            "/p",
            deny,
            ItemState::Missing,
            T0 + 2,
            |_| false,
            |_| builder("b2")
        )
        .is_err());
    assert!(store.ask("/p", deny, ItemState::Missing, T0 + 2).is_err());
    assert!(store.decline("/p", deny, T0 + 2).is_err());
    let row = store.get("/p", &deny.id).unwrap_or_else(|| panic!("row"));
    assert_eq!(row.state, JobState::Filled);
    assert_eq!(row.builder.map(|b| b.branch), Some("b".to_string()));
    assert!(store
        .opened("/p", deny, &"d".repeat(40), (8, "wrong"), vec![], T0 + 3)
        .is_err());
    store
        .opened(
            "/p",
            deny,
            &"c".repeat(40),
            (9, "link"),
            vec!["full".into()],
            T0 + 4,
        )
        .unwrap();
    let (declined, with_it) = store.decline("/p", deny, T0 + 5).unwrap();
    assert_eq!(declined.state, JobState::Declined);
    assert_eq!(declined.pull(), Some(9));
    assert_eq!(declined.pull_url.as_deref(), Some("link"));
    assert_eq!(declined.changed_sets, ["full"]);
    assert!(with_it.is_empty());
    let retry = store
        .start_with(
            "/p",
            deny,
            ItemState::Missing,
            T0 + 6,
            |_| false,
            |_| builder("b2"),
        )
        .unwrap();
    assert_eq!(retry.state, JobState::Running);
    assert_eq!((retry.pull(), retry.pull_url), (None, None));
    assert!(retry.changed_sets.is_empty());
}

#[test]
fn an_asked_row_holds_its_card_and_expires_with_it() {
    let dir = temp("expire");
    let store = Jobs::new(&dir);
    let deny = job("rust.cargo-deny").unwrap_or_else(|| panic!("job"));
    store
        .ask("/p", deny, ItemState::Missing, T0)
        .unwrap_or_else(|e| panic!("{e}"));
    store
        .set_card("/p", deny, "card")
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(store.ask("/p", deny, ItemState::Missing, T0 + 1).is_err());
    assert_eq!(store.expire_asked(T0 + ASK_MS - 1), Ok(0));
    assert_eq!(store.expire_asked(T0 + ASK_MS), Ok(1));
    let row = store.get("/p", &deny.id).unwrap_or_else(|| panic!("row"));
    assert_eq!(row.state, JobState::Declined);
    assert!(row.error.is_some());
    assert!(store
        .ask("/p", deny, ItemState::Missing, T0 + ASK_MS)
        .is_ok());
    let row = store
        .refuse("/p", deny, "no clone", T0 + ASK_MS)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(row.state, JobState::Failed);
    assert_eq!(row.error.as_deref(), Some("no clone"));
}

#[test]
fn a_setup_claims_only_a_job_that_has_a_row() {
    let dir = temp("claim");
    let store = Jobs::new(&dir);
    let deny = job("rust.cargo-deny").unwrap_or_else(|| panic!("job"));
    store.claim("/p", &deny.id, "c1").unwrap();
    assert!(store.get("/p", &deny.id).is_none());
    store.refuse("/p", deny, "no clone", T0).unwrap();
    store.claim("/p", &deny.id, "c1").unwrap();
    let row = store.get("/p", &deny.id).unwrap_or_else(|| panic!("row"));
    assert_eq!(row.setup.as_deref(), Some("c1"));
    assert_eq!(row.updated_ms, T0);
}

#[test]
fn a_restart_fails_running_jobs() {
    let dir = temp("restart");
    let store = Jobs::new(&dir);
    let deny = job("rust.cargo-deny").unwrap_or_else(|| panic!("job"));
    store
        .start_with(
            "/p",
            deny,
            ItemState::Missing,
            T0,
            |_| false,
            |_| builder("b"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(store.stop_running("restart"), Ok(1));
    let row = store.get("/p", &deny.id).unwrap_or_else(|| panic!("row"));
    assert_eq!(row.state, JobState::Failed);
    assert!(store.ask("/p", deny, ItemState::Missing, T0).is_ok());
    assert!(store.decline("/p", deny, T0).is_ok());
}

#[test]
fn a_job_stopped_by_a_restart_tells_that_and_not_what_it_started_from() {
    let dir = temp("restart-gone");
    let store = Jobs::new(&dir);
    let deny = job("rust.cargo-deny").unwrap_or_else(|| panic!("job"));
    let plan = |row: &mut Row| {
        let base = Base {
            gone: Some("agent/checks-gone".to_string()),
            ..Base::default()
        };
        row.error = base.note();
        row.base = Some(base);
        builder("b")
    };
    let started = store
        .start_with("p", deny, ItemState::Missing, T0, |_| false, plan)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(started.error.is_some());
    assert_eq!(store.stop_running("restart"), Ok(1));
    let row = store.get("p", &deny.id).unwrap_or_else(|| panic!("row"));
    assert_eq!(row.error, None);
    let built = row.builder.unwrap_or_else(|| panic!("builder"));
    assert_eq!(built.error.as_deref(), Some("restart"));
}

#[test]
fn the_brief_names_the_project_the_item_and_the_acceptance_checks() {
    let deny = job("rust.cargo-deny").unwrap_or_else(|| panic!("job"));
    let text = brief(
        deny,
        "/src/app",
        &[".".to_string()],
        Some("/src/app/docs/map.md"),
    );
    assert!(text.contains("/src/app"));
    assert!(!text.contains("{project}"));
    assert!(text.contains("dependency-policy"));
    for accept in &deny.accept {
        assert!(text.contains(accept.as_str()));
    }
    assert!(text.contains("/src/app/docs/map.md"));
}

type Tree = Vec<(&'static str, &'static str)>;

#[test]
fn the_new_jobs_flip_their_items_with_the_change_their_brief_asks_for() {
    let ci = |run: &'static str| -> Tree {
        vec![("go.mod", "module x\n"), (".github/workflows/ci.yml", run)]
    };
    let pkg = |extra: &'static str| -> Tree { vec![("Package.swift", extra)] };
    let cases: Vec<(&str, Tree, Tree)> = vec![
        (
            "go.race-in-full",
            ci("on: pull_request\nrun: go test ./...\n"),
            ci("on: pull_request\nrun: go test -race ./...\n"),
        ),
        (
            "swift.strict-concurrency",
            pkg("// swift-tools-version:5.10\n"),
            pkg("// swift-tools-version:5.10\n.enableUpcomingFeature(\"StrictConcurrency\")\n"),
        ),
        (
            "swift.strict-concurrency",
            vec![
                ("Package.swift", "\n"),
                ("App.xcodeproj/project.pbxproj", "SWIFT_VERSION = 5.0;\n"),
            ],
            vec![
                ("Package.swift", "\n"),
                (
                    "App.xcodeproj/project.pbxproj",
                    "SWIFT_STRICT_CONCURRENCY = complete;\n",
                ),
            ],
        ),
    ];
    for (id, before, after) in cases {
        let job = job(id).unwrap_or_else(|| panic!("{id}"));
        let before = card_of(&before);
        assert!(fits(job, &before), "{id}");
        assert!(
            flipped(item_state(job, &before), job, &card_of(&after)),
            "{id}"
        );
    }
}
