use crate::acting_ops_tests::FakeRoom;
use crate::commands::{rows, INTERNAL, PLANNED, USER_ONLY};
use crate::daemon::FirstScan;
use crate::daemon_wiring::{Ops, Wired};
use crate::layout::Layout;
use crate::op_kinds::{family_lists, home, homes, known_ops, Family, Home, FAMILIES, FAMILY_NAMES};
use crate::quiet_ops::QUIET_READS;
use notchling_events::registry;
use notchling_local_api::{ops, Handler, OpHome, OpSpec, Tier};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rig(tag: &str) -> (Root, Wired, Ops) {
    let root = std::env::temp_dir().join(format!("nl-kinds-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let sessions = Arc::new(Mutex::new(json!([])));
    let wired = Wired::build(
        &layout,
        sessions.clone(),
        Arc::new(FakeRoom::default()),
        (0, 0),
    );
    let ops = wired.ops(&layout, sessions, FirstScan::open(), Duration::ZERO);
    (Root(root), wired, ops)
}

const NEVER_QUIET_LIMITS: &[&str] = &["limits.set_mode", "cost.summary", "cost.report"];

fn every_op_name() -> Vec<String> {
    let mut names: Vec<String> = ops::SOURCES
        .iter()
        .flat_map(|source| source.lines())
        .filter(|l| l.trim_start().starts_with("pub const"))
        .filter_map(|l| l.split('"').nth(1).map(str::to_owned))
        .collect();
    for limits in [
        "limits.status",
        "limits.set_mode",
        "cost.summary",
        "cost.report",
        "limits.usage",
    ] {
        names.push(limits.to_owned());
    }
    names
}

#[test]
fn every_op_has_a_home() {
    let names = every_op_name();
    assert!(names.len() > 70, "{}", names.len());
    for name in &names {
        assert!(
            homes().iter().any(|(op, _)| op == name),
            "{name} has no home in the op_kinds families"
        );
    }
    for (op, _) in homes() {
        assert!(
            names.iter().any(|name| name == op),
            "{op} is in the op_kinds families but not in the ops of local-api"
        );
    }
    let mut seen: Vec<&str> = homes().iter().map(|(op, _)| *op).collect();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), homes().len(), "an op is listed twice");
    assert_eq!(known_ops().len(), homes().len());
}

#[test]
fn each_family_lists_its_ops_sorted_and_once() {
    let picks: [fn(&Family) -> &'static [&'static str]; 5] = [
        |f| f.reads_by_agents,
        |f| f.own_quiet,
        |f| f.never_quiet,
        |f| f.reads,
        |f| f.acts,
    ];
    for family in FAMILIES {
        let names: Vec<&str> = family.homes.iter().map(|(op, _)| *op).collect();
        assert!(names.windows(2).all(|w| w[0] < w[1]), "{names:?}");
        for pick in picks {
            let list = pick(family);
            assert!(list.windows(2).all(|w| w[0] < w[1]), "{list:?}");
        }
    }
}

#[test]
fn named_kinds_exist() {
    for (op, home) in homes() {
        if let Home::Kind(kind) = home {
            assert!(registry::find(kind).is_some(), "{op} names {kind}");
        }
    }
}

#[test]
fn own_quiet_ops_are_quiet() {
    let (_root, wired, ops) = rig("own");
    let reads_by_agents = family_lists(|f| f.reads_by_agents);
    for op in family_lists(|f| f.own_quiet) {
        assert_eq!(home(op), OpHome::Quiet, "{op}");
        let want = if reads_by_agents.contains(&op) {
            OpSpec::AGENT_READ
        } else {
            OpSpec::APP_QUIET
        };
        assert_eq!(ops.spec(op), Some(want), "{op}");
    }
    wired.close();
}

#[test]
fn quiet_reads_match_quiet_ops_rs() {
    let (_root, wired, ops) = rig("reads");
    let reads_by_agents = family_lists(|f| f.reads_by_agents);
    for op in QUIET_READS {
        assert_eq!(home(op), OpHome::Quiet, "{op}");
        let want = if reads_by_agents.contains(&op) {
            OpSpec::AGENT_READ
        } else {
            OpSpec::APP_QUIET
        };
        assert_eq!(ops.spec(op), Some(want), "{op}");
    }
    wired.close();
}

#[test]
fn never_quiet_ops_are_not_quiet() {
    let (_root, wired, ops) = rig("never");
    let never_quiet = family_lists(|f| f.never_quiet);
    for op in never_quiet.iter().chain(NEVER_QUIET_LIMITS.iter()) {
        assert!(!ops.spec(op).is_some_and(|s| s.quiet_ok), "{op}");
    }
    wired.close();
}

#[test]
fn an_op_with_its_own_kind_is_never_quiet_or_called() {
    for (op, kind) in homes() {
        if matches!(kind, Home::Kind(_)) {
            assert_eq!(home(op), OpHome::Kind, "{op}");
        }
    }
    assert_eq!(home("not.an.op"), OpHome::Called);
}

#[test]
fn every_op_is_classified_once_by_the_old_lists() {
    let names = every_op_name();
    let own_quiet = family_lists(|f| f.own_quiet);
    let never_quiet = family_lists(|f| f.never_quiet);
    for name in &names {
        let op = name.as_str();
        let in_quiet = QUIET_READS.contains(&op);
        let in_own = own_quiet.contains(&op);
        let in_never = never_quiet.contains(&op) || NEVER_QUIET_LIMITS.contains(&op);
        assert_eq!(
            [in_quiet, in_own, in_never].iter().filter(|x| **x).count(),
            1,
            "{op} must be in exactly one of QUIET_READS, OWN_QUIET and NEVER_QUIET"
        );
    }
}

#[test]
fn a_quiet_read_poll_that_syncs_is_recorded_when_it_asks_for_the_sync() {
    let (_root, wired, ops) = rig("loud");
    for op in ["accounts.list", "providers.list"] {
        assert!(!ops.loud(op, &json!({"sync": false})), "{op}");
        assert!(ops.loud(op, &json!({"sync": true})), "{op}");
    }
    for op in ["providers.usage", "limits.usage"] {
        assert!(!ops.loud(op, &json!({})), "{op}");
        assert!(ops.loud(op, &json!({"refresh": true})), "{op}");
    }
    assert!(!ops.loud("lanes.list", &json!({"sync": true})));
    assert!(!ops.loud("bridge.status", &Value::Null));
    wired.close();
}

const SERVED_ELSEWHERE: &[&str] = &[
    ops::CLUSTER_JOB_FILES,
    ops::WORKSPACE_REMOVE,
    ops::LOG_CHAIN_START,
    ops::HELLO,
    ops::DAEMON_STATUS,
    ops::EVENTS_SUBSCRIBE,
    ops::LOG_VERIFY,
    ops::LOG_AUDIT_DELETE,
];

#[test]
fn the_registry_and_the_tiers_agree() {
    let (_root, wired, ops) = rig("tiers");
    let mut wrong: Vec<String> = Vec::new();
    let mut check = |op: &str, want: Option<Tier>, what: &str| {
        let Some(spec) = ops.spec(op) else {
            if !SERVED_ELSEWHERE.contains(&op) {
                wrong.push(format!("{op} ({what}) has no spec"));
            }
            return;
        };
        if want.is_some_and(|tier| spec.tier != tier) {
            wrong.push(format!("{op} ({what}) is {:?}", spec.tier));
        }
    };
    for row in rows() {
        for used in row.ops {
            let want = if used.tier == "app" {
                Tier::App
            } else {
                Tier::Agent
            };
            check(used.op, Some(want), &format!("command {}", row.command));
        }
    }
    for user in USER_ONLY {
        check(user.op, Some(Tier::App), "user only");
    }
    for planned in PLANNED {
        check(planned.op, None, "planned");
    }
    for internal in INTERNAL {
        let want = match internal.why {
            "app_ui" => Some(Tier::App),
            _ => None,
        };
        check(internal.op, want, internal.why);
    }
    wired.close();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn every_family_file_is_registered() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../notchlingd-core/src/op_kinds");
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    files.sort();
    let mut registered: Vec<String> = FAMILY_NAMES.iter().map(|name| (*name).to_owned()).collect();
    registered.sort();
    assert_eq!(files, registered);
}
