use super::*;
use crate::checks::gate::OnTimeout;

const SHA: &str = "aaaa";

fn gate(on: bool, retries: u32, tools: &[TurnTool]) -> ProjectGate {
    ProjectGate {
        on,
        max_retries: retries,
        feedback: tools.iter().copied().collect(),
        ..ProjectGate::default()
    }
}

fn approval(set: &str, hash: &str, at: &str) -> Approval {
    Approval {
        project: "shop".to_string(),
        set: set.to_string(),
        hash: hash.to_string(),
        by: "mac".to_string(),
        at: at.to_string(),
        from: None,
    }
}

fn record() -> Record {
    Record {
        setup: "c1".to_string(),
        project: "shop".to_string(),
        at_ms: 1,
        file: Some(Written {
            sha256: SHA.to_string(),
            new_folder: true,
        }),
        approvals: vec![Approved {
            set: "fast".to_string(),
            hash: "h1".to_string(),
            at: Some("2027-01-02T08:00:00Z".to_string()),
        }],
        gate: Some(GateWrote {
            before: gate(false, 3, &[]),
            after: gate(true, 2, &TurnTool::ALL),
        }),
        pending: None,
        hook: Some(Hooked {
            mark: Some("m1".to_string()),
        }),
        places: Vec::new(),
        undone_ms: None,
    }
}

fn as_written() -> Now {
    Now {
        file: Some(SHA.to_string()),
        tracked: Some(false),
        approvals: vec![approval("fast", "h1", "2027-01-02T08:00:00Z")],
        gate: gate(true, 2, &TurnTool::ALL),
        hook: Some("m1".to_string()),
        ..Now::default()
    }
}

fn place(pull: Option<u64>, work: bool) -> PlaceNow {
    PlaceNow {
        job: "rust.rustfmt".to_string(),
        branch: "agent/checks-rust-rustfmt".to_string(),
        folder: "there".to_string(),
        pull,
        work,
    }
}

fn names(parts: &[Part]) -> Vec<String> {
    parts.iter().map(name).collect()
}

fn name(part: &Part) -> String {
    match part {
        Part::Job { job, state } => format!("job {job} {state:?}"),
        Part::Branch { branch, .. } => format!("branch {branch}"),
        Part::Gate {
            field,
            tool,
            from,
            to,
        } => {
            let tool = tool.map(|t| format!(" {}", t.as_str()));
            format!("{field}{} {from}>{to}", tool.unwrap_or_default())
        }
        Part::Hook => "hook".to_string(),
        Part::Approval { set, hash } => format!("approval {set} {hash}"),
        Part::Aside { path, .. } => format!("aside {path}"),
        Part::File { path, .. } => path.to_string(),
    }
}

fn kept(plan: &Plan) -> Vec<(String, Reason)> {
    plan.stays
        .iter()
        .map(|s| (name(&s.what), s.reason))
        .collect()
}

#[test]
fn a_setup_nobody_touched_goes_back_whole() {
    let plan = plan(&record(), &as_written());
    assert_eq!(
        names(&plan.back),
        [
            "on on>off",
            "maxRetries 2>3",
            "feedback codex on>off",
            "feedback antigravity on>off",
            "hook",
            "approval fast h1",
            CONFIG_PATH,
        ]
    );
    assert!(plan.stays.is_empty(), "{:?}", plan.stays);
}

#[test]
fn one_changed_gate_value_stays_and_the_rest_goes_back() {
    let mut now = as_written();
    now.gate.max_retries = 5;
    let found = plan(&record(), &now);
    assert_eq!(
        kept(&found),
        [("maxRetries 5>3".to_string(), Reason::Changed)]
    );
    assert!(names(&found.back).contains(&"on on>off".to_string()));
    let wrote = record().gate.unwrap();
    assert_eq!(gate_back(&wrote, &now.gate), gate(false, 5, &[]));
}

#[test]
fn a_value_the_setup_left_alone_is_named_when_the_user_changed_it() {
    let mut now = as_written();
    now.gate.on_timeout = OnTimeout::Block;
    let found = plan(&record(), &now);
    assert_eq!(
        kept(&found),
        [("onTimeout block>pass".to_string(), Reason::Changed)]
    );
    let back = gate_back(&record().gate.unwrap(), &now.gate);
    assert_eq!(back.on_timeout, OnTimeout::Block);
}

#[test]
fn a_gate_the_user_turned_off_has_nothing_to_put_back() {
    let mut now = as_written();
    now.gate = ProjectGate {
        turned_off: true,
        ..gate(false, 3, &[])
    };
    let wrote = record().gate.unwrap();
    assert!(!names(&plan(&record(), &now).back)
        .iter()
        .any(|n| n.starts_with("on ")));
    assert_eq!(gate_back(&wrote, &now.gate), now.gate);
}

#[test]
fn the_file_goes_only_when_it_is_the_setups_and_git_does_not_track_it() {
    let reason = |file: Option<&str>, tracked: Option<bool>| {
        let now = Now {
            file: file.map(str::to_string),
            tracked,
            ..Now::default()
        };
        let only = Record {
            file: record().file,
            ..Record::default()
        };
        let found = plan(&only, &now);
        (
            found.back.len(),
            found.stays.first().map(|stay| stay.reason),
        )
    };
    assert_eq!(reason(Some(SHA), Some(false)), (1, None));
    assert_eq!(
        reason(Some(SHA), Some(true)),
        (0, Some(Reason::TrackedByGit))
    );
    assert_eq!(reason(Some(SHA), None), (0, Some(Reason::Unread)));
    assert_eq!(
        reason(Some("bbbb"), Some(false)),
        (0, Some(Reason::Changed))
    );
    assert_eq!(reason(None, Some(false)), (0, None));
}

#[test]
fn an_approval_the_user_gave_again_or_a_newer_one_stays() {
    let only = Record {
        approvals: record().approvals,
        ..Record::default()
    };
    let with = |approvals: Vec<Approval>| {
        plan(
            &only,
            &Now {
                approvals,
                ..Now::default()
            },
        )
    };
    let again = with(vec![approval("fast", "h1", "2027-01-02T09:00:00Z")]);
    assert!(again.back.is_empty());
    assert_eq!(
        kept(&again),
        [("approval fast h1".to_string(), Reason::Changed)]
    );
    let newer = with(vec![
        approval("fast", "h2", "2027-01-02T09:00:00Z"),
        approval("fast", "h1", "2027-01-02T08:00:00Z"),
        approval("fast", "h0", "2027-01-01T08:00:00Z"),
        approval("slow", "h3", "2027-01-02T09:00:00Z"),
    ]);
    assert_eq!(names(&newer.back), ["approval fast h1"]);
    assert_eq!(
        kept(&newer),
        [("approval fast h2".to_string(), Reason::Changed)]
    );
}

#[test]
fn the_hook_stays_when_it_was_edited_or_another_gate_needs_it() {
    let only = Record {
        hook: record().hook,
        ..Record::default()
    };
    let with = |hook: Option<&str>, hook_needed: bool| {
        plan(
            &only,
            &Now {
                hook: hook.map(str::to_string),
                hook_needed,
                ..Now::default()
            },
        )
    };
    assert_eq!(names(&with(Some("m1"), false).back), ["hook"]);
    assert_eq!(
        kept(&with(Some("m1"), true)),
        [("hook".to_string(), Reason::Needed)]
    );
    assert_eq!(
        kept(&with(Some("m2"), false)),
        [("hook".to_string(), Reason::Changed)]
    );
    assert_eq!(with(None, true), Plan::default());
}

#[test]
fn waiting_jobs_come_before_the_running_one_and_branches_with_work_stay() {
    let now = Now {
        jobs: vec![
            ("b".to_string(), JobNow::Running),
            ("a".to_string(), JobNow::Waiting),
        ],
        places: vec![
            place(None, false),
            place(None, true),
            place(Some(7), true),
            place(Some(8), false),
        ],
        ..Now::default()
    };
    let found = plan(&Record::default(), &now);
    assert_eq!(
        names(&found.back),
        [
            "job a Waiting",
            "job b Running",
            "branch agent/checks-rust-rustfmt"
        ]
    );
    let stays: Vec<_> = found.stays.iter().map(|s| (s.reason, s.pull)).collect();
    assert_eq!(
        stays,
        [
            (Reason::HasWork, None),
            (Reason::HasPullRequest, Some(7)),
            (Reason::HasPullRequest, Some(8)),
        ]
    );
}

#[test]
fn a_gate_that_still_waits_is_called_off_only_when_it_is_this_setups() {
    let sets = BTreeMap::from([("fast".to_string(), "h1".to_string())]);
    let only = Record {
        pending: Some(sets.clone()),
        ..Record::default()
    };
    let with = |pending| {
        plan(
            &only,
            &Now {
                pending,
                ..Now::default()
            },
        )
    };
    assert_eq!(names(&with(Some(sets)).back), ["on waiting>off"]);
    assert_eq!(with(None), Plan::default());
    let other = BTreeMap::from([("fast".to_string(), "h9".to_string())]);
    assert_eq!(with(Some(other)), Plan::default());
}

#[test]
fn what_is_back_already_is_not_planned_again_and_the_hash_follows_the_plan() {
    let after = Now {
        gate: gate(false, 3, &[]),
        ..Now::default()
    };
    assert_eq!(plan(&record(), &after), Plan::default());
    let whole = plan(&record(), &as_written());
    assert_eq!(whole.hash("c1"), plan(&record(), &as_written()).hash("c1"));
    assert_ne!(whole.hash("c1"), whole.hash("c2"));
    assert_ne!(whole.hash("c1"), plan(&record(), &after).hash("c1"));
}

struct Folder(PathBuf);

impl Folder {
    fn new(tag: &str) -> Folder {
        let name = format!("undo-{tag}-{}", std::process::id());
        let at = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).unwrap();
        Folder(at)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_store_keeps_one_row_a_setup_and_drops_an_undone_one_first() {
    let at = Folder::new("store");
    let setups = Setups::new(&at.0);
    assert_eq!(setups.all().unwrap(), []);
    setups.begin("c0", "shop", 1).unwrap();
    setups.begin("c0", "shop", 9).unwrap();
    setups.change("c0", |r| r.file = record().file).unwrap();
    setups.change("unknown", |r| r.at_ms = 7).unwrap();
    let rows = Setups::new(&at.0).all().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].at_ms, &rows[0].file), (1, &record().file));
    for n in 1..MAX_RECORDS {
        setups.begin(&format!("c{n}"), "shop", 2).unwrap();
    }
    setups.change("c5", |r| r.undone_ms = Some(3)).unwrap();
    setups.begin("last", "shop", 4).unwrap();
    let rows = setups.all().unwrap();
    assert_eq!(rows.len(), MAX_RECORDS);
    assert!(rows.iter().all(|r| r.setup != "c5"));
    assert_eq!(rows.last().unwrap().setup, "last");
}

#[test]
fn a_store_that_does_not_parse_is_left_as_it_is() {
    let at = Folder::new("broken");
    let file = at.0.join(FILE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "{").unwrap();
    let setups = Setups::new(&at.0);
    assert!(setups.all().is_err());
    assert!(setups.begin("c1", "shop", 1).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{");
}

#[test]
fn a_hook_goes_over_to_the_newest_setup_that_needs_it() {
    let at = Folder::new("heir");
    let setups = Setups::new(&at.0);
    for setup in ["c1", "old", "new", "undone", "idle"] {
        setups.begin(setup, setup, 1).unwrap();
    }
    let hook = record().hook;
    setups.change("c1", |r| r.hook.clone_from(&hook)).unwrap();
    setups.change("undone", |r| r.undone_ms = Some(3)).unwrap();
    let held = || {
        let rows = setups.all().unwrap().into_iter();
        let held = rows.filter(|r| r.hook.is_some());
        held.map(|r| (r.setup, r.hook)).collect::<Vec<_>>()
    };

    setups.pass_hook("c1", |_| false).unwrap();
    setups.pass_hook("c1", |r| r.setup == "c1").unwrap();
    assert_eq!(held(), [("c1".to_string(), hook.clone())]);
    setups.pass_hook("c1", |r| r.setup != "idle").unwrap();
    assert_eq!(held(), [("new".to_string(), hook)]);
    setups.pass_hook("c1", |r| r.setup == "old").unwrap();
    assert_eq!(held().len(), 1, "c1 has no hook left to pass on");
}

#[test]
fn a_mark_follows_only_the_hook_it_was_taken_of() {
    let at = Folder::new("mark");
    let setups = Setups::new(&at.0);
    for (setup, mark) in [("c1", "m1"), ("c2", "theirs")] {
        setups.begin(setup, "shop", 1).unwrap();
        let mark = Some(mark.to_string());
        setups
            .change(setup, |r| r.hook = Some(Hooked { mark }))
            .unwrap();
    }
    setups.hook_moved("m1", "m2").unwrap();
    let marks = setups.all().unwrap().into_iter();
    let marks: Vec<_> = marks.filter_map(|r| r.hook?.mark).collect();
    assert_eq!(marks, ["m2", "theirs"]);
}

#[test]
fn a_hook_passed_on_replaces_the_older_note_of_its_heir() {
    let at = Folder::new("heir-note");
    let setups = Setups::new(&at.0);
    for (setup, mark) in [("c1", "now"), ("heir", "gone")] {
        setups.begin(setup, setup, 1).unwrap();
        let mark = Some(mark.to_string());
        let hooked = |r: &mut Record| r.hook = Some(Hooked { mark });
        setups.change(setup, hooked).unwrap();
    }
    setups.pass_hook("c1", |r| r.setup == "heir").unwrap();
    let rows = setups.all().unwrap();
    assert_eq!(rows[0].hook, None);
    let heir = rows[1].hook.as_ref().and_then(|hook| hook.mark.as_deref());
    assert_eq!(heir, Some("now"));
}

fn aside(path: &str, sha256: &str) -> Aside {
    Aside {
        path: path.to_string(),
        sha256: sha256.to_string(),
    }
}

#[test]
fn a_file_an_undo_left_aside_comes_back_when_none_is_there() {
    let only_file = Record {
        file: record().file,
        ..Record::default()
    };
    let now = |sha: &str, tracked: bool| Now {
        tracked: Some(tracked),
        asides: vec![aside("new", sha), aside("old", SHA)],
        ..Now::default()
    };
    for (sha, tracked, back, why) in [
        (SHA, false, vec!["aside new", CONFIG_PATH], None),
        (SHA, true, vec!["aside new"], Some(Reason::TrackedByGit)),
        ("edited", false, vec!["aside new"], Some(Reason::Changed)),
    ] {
        let plan = plan(&only_file, &now(sha, tracked));
        assert_eq!(names(&plan.back), back, "{sha} {tracked}");
        let second = ("aside old".to_string(), Reason::FileThere);
        let file = why.map(|why| (CONFIG_PATH.to_string(), why));
        let stays: Vec<_> = [second].into_iter().chain(file).collect();
        assert_eq!(kept(&plan), stays, "{sha} {tracked}");
    }
}

#[test]
fn a_file_left_aside_never_takes_the_place_of_another() {
    let now = Now {
        asides: vec![aside("left", "edited")],
        ..as_written()
    };
    let plan = plan(&record(), &now);
    assert!(names(&plan.back).contains(&CONFIG_PATH.to_string()));
    let left = ("aside left".to_string(), Reason::FileThere);
    assert_eq!(kept(&plan), [left]);
}
