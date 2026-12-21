use super::*;
use crate::checks::{config, files::Probe};

fn resolve(selector: &str) -> ResolvedSet {
    let file = config::parse(&json!({"version":1,"sets":{
        "fast":{"steps":[{"id":"test","run":["cargo","test"]}]},
        "full":{"extends":"fast","steps":[{"id":"fmt","run":["cargo","fmt"],"machines":"macos"}]},
        "nightly":{"extends":"full","steps":[
            {"id":"mutants","run":["cargo","mutants"],"machines":selector},
            {"id":"fuzz","run":["cargo","fuzz"],"machines":"windows"}]}
    }}).to_string()).unwrap();
    config::resolve(&file, SET, &|_| Probe::Missing).unwrap()
}

#[test]
fn machine_selection_survives_inheritance_and_is_bound_to_approval() {
    let set = resolve("linux");
    assert_eq!(set.budget_seconds, 14400);
    assert_eq!(set.steps.len(), 4);
    let h = config::hash(&set);
    assert_ne!(h, config::hash(&resolve("oven")));
    assert_ne!(approval(&h, "a", "a/r"), approval(&h, "b", "a/r"));
    assert_ne!(approval(&h, "a", "a/r"), approval(&h, "a", "a/fork"));
    for bad in [json!(42), json!(""), json!("a;b"), json!(["linux"])] {
        assert!(config::parse(
            &json!({"version":1,"sets":{"nightly":{"steps":[
                {"id":"bad","run":["make"],"machines":bad}
            ]}}})
            .to_string()
        )
        .is_err());
    }
}

fn machine(name: &str, os: &str, org: &str) -> Machine {
    Machine {
        name: name.into(),
        node: name.into(),
        organization: org.into(),
        conditions: Conditions {
            local_ms: 7_200_000,
            idle: true,
            on_power: true,
            os: os.into(),
        },
    }
}

#[test]
fn wall_applies_to_default_os_and_exact_name_even_for_run_now() {
    let others = [machine("oven", "linux", "b"), machine("desk", "macos", "b")];
    for manual in [false, true] {
        assert!(assignments(
            &resolve("oven"),
            "a",
            &others,
            Window::default(),
            manual,
            |_, _| false
        )
        .is_empty());
    }
    let fleet = [
        others[0].clone(),
        machine("mini", "macos", "a"),
        machine("lab", "linux", "a"),
        machine("tower", "windows", "a"),
    ];
    let jobs = |s| {
        assignments(
            &resolve(s),
            "a",
            &fleet,
            Window::default(),
            false,
            |_, _| false,
        )
    };
    assert_eq!(
        jobs("linux"),
        BTreeMap::from([(1, vec![0, 1]), (2, vec![2]), (3, vec![3])])
    );
    assert_eq!(jobs("lab"), jobs("linux"));
    assert!(!jobs("oven").contains_key(&2));
    assert!(assignments(
        &resolve("linux"),
        "a",
        &fleet,
        Window::default(),
        false,
        |_, day| day == 0
    )
    .is_empty());
}

#[test]
fn local_windows_are_half_open_and_idle_on_power_is_required_even_when_manual() {
    let w = Window::default();
    assert_eq!(w.times(), json!({"start":"01:00","end":"06:00"}));
    for (minute, ready) in [(59, false), (60, true), (359, true), (360, false)] {
        let mut c = machine("oven", "linux", "a").conditions;
        c.local_ms = minute * 60_000;
        assert_eq!(c.ready(w, false), ready);
        assert!(c.ready(w, true));
        c.idle = false;
        assert!(!c.ready(w, false) && !c.ready(w, true));
        c.idle = true;
        c.on_power = false;
        assert!(!c.ready(w, false) && !c.ready(w, true));
    }
    let w = Window::parse("23:00", "03:00").unwrap();
    assert_eq!(w.night(DAY_MS - 1), w.night(DAY_MS + 1));
    assert_eq!(w.remaining_secs(DAY_MS), Some(10800));
    for time in ["00:60", "25:00", "03:00", "3:00", "+1:00"] {
        assert!(Window::parse(time, "03:00").is_none());
    }
}

#[test]
fn the_window_end_is_the_instant_the_local_clock_reads_its_end_across_dst() {
    const H: i64 = 3_600_000;
    let w = Window::default();
    let switch = 2 * H;
    let spring = |t: i64| Some(if t < switch { 3600 } else { 7200 });
    let start = H / 2;
    assert_eq!(start + 3600 * 1000, 90 * 60_000);
    let end = w.end_instant(start, spring).unwrap();
    assert_eq!(end + 7200 * 1000, 6 * H);
    assert_eq!(end - start, 7 * H / 2);
    let fall = |t: i64| Some(if t < switch { 7200 } else { 3600 });
    let start = -H / 2;
    let end = w.end_instant(start, fall).unwrap();
    assert_eq!(end + 3600 * 1000, 6 * H);
    assert_eq!(end - start, 11 * H / 2);
    let fixed = |_| Some(0);
    assert_eq!(w.end_instant(2 * H, fixed), Some(6 * H));
    assert_eq!(w.end_instant(7 * H, fixed), None);
    assert_eq!(w.end_instant(2 * H, |_| None), None);
}

#[test]
fn only_a_verified_nonfork_default_head_can_supply_the_detached_checkout() {
    let repo = "acme/client";
    let meta = json!({"full_name":repo,"default_branch":"stable","fork":false});
    let mut head =
        json!({"ref":"refs/heads/stable","object":{"type":"commit","sha":"a".repeat(40)}});
    let pin = Pin::resolve(repo, &meta, &head).unwrap();
    let plan = pin.checkout().unwrap();
    assert_eq!(plan[1].last(), Some(&pin.commit));
    assert_eq!(
        plan[2],
        ["checkout", "--quiet", "--detach", &pin.commit, "--"]
    );
    assert!(!json!(plan).to_string().contains("stable"));
    for invalid in [
        json!({"fork":true,"full_name":repo,"default_branch":"stable"}),
        json!({"full_name":repo,"default_branch":"stable"}),
        json!({"fork":false,"full_name":"x/r","default_branch":"stable"}),
    ] {
        assert!(Pin::resolve(repo, &invalid, &head).is_none());
    }
    for branch in [
        "refs/heads/topic",
        "refs/pull/1/head",
        "refs/tags/stable",
        "HEAD",
    ] {
        head["ref"] = json!(branch);
        assert!(Pin::resolve(repo, &meta, &head).is_none());
    }
    head["ref"] = json!("refs/heads/stable");
    for bad in ["main", "HEAD", "a1b2c3d", &"z".repeat(40), &"0".repeat(40)] {
        head["object"]["sha"] = json!(bad);
        assert!(Pin::resolve(repo, &meta, &head).is_none());
    }
}

#[test]
fn findings_are_structured_and_bounded() {
    let print = mutant("MISSED   src/lib.rs:12:5: replace parse::key -> bool with false")
        .unwrap()
        .print()
        .unwrap();
    assert_eq!(print.key, "mutant:src/lib.rs:parse::key");
    assert_eq!(
        mutant("a.rs:3:4: replace + with - in total")
            .unwrap()
            .print()
            .unwrap()
            .key,
        "mutant:a.rs:total"
    );
    assert!(mutant("../../file:1:2: replace parse").is_none());
    assert!(mutant("random tool text").is_none());
    let hash = sha256_hex(b"sample");
    let fuzz = Finding::Fuzz {
        target: "parse".into(),
        hash: hash.clone(),
    };
    assert_eq!(fuzz.print().unwrap().key, format!("fuzz:parse:{hash}"));
}

#[test]
fn existing_databases_get_node_only_history_and_windows() {
    use notchling_engine::store_class::{table_class, Class};
    let db = rusqlite::Connection::open_in_memory().unwrap();
    notchling_engine::store::testkit::migrate(&db).unwrap();
    db.execute_batch("DROP TABLE checks_runs; DROP TABLE checks_windows; PRAGMA user_version=22;")
        .unwrap();
    notchling_engine::store::testkit::migrate(&db).unwrap();
    for table in ["checks_runs", "checks_windows"] {
        assert_eq!(table_class(table), Some(Class::Node));
        assert!(db.prepare(&format!("SELECT * FROM {table}")).is_ok());
    }
}
