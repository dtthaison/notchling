use super::setup_commit_tests::{folder_of, trees};
use super::setup_limit_tests::no_room;
use super::setup_parts_review_tests::{FakeBuilder, Gate, Pool, Rig};
use super::setup_queue_tests::{allow, git, real_rig, row};
use super::setup_room_tests::{linked_in, sweep, waiting};
use crate::checks_mistakes_build::commit::untrusted_tests::{same_size_edit, Planted};
use crate::cluster_dispatch_delegate::DelegateRunner;
use crate::consent_testkit::agent_caller;
use crate::op_group::OpGroup;
use notchling_engine::delegate::options::Tool;
use notchling_local_api::ops;
use notchling_work::checks::upgrades::{job, JobState};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const POLICY: &str = "rust.cargo-deny";
const NESTED: &str = "holds another git repository";
const MOVED: &str = "no longer on the job's own branch";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Plant {
    Nested,
    Pointer,
}

struct Planter {
    plant: Plant,
    planted: Arc<Planted>,
    own: PathBuf,
    code: i32,
    says: String,
}

impl DelegateRunner for Planter {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        let folder = folder_of(args);
        std::fs::write(folder.join("deny.toml"), "[bans]\n").unwrap();
        match self.plant {
            Plant::Nested => {
                self.planted.repository(&folder.join("foo"));
                git(folder, &["add", "foo"]);
            }
            Plant::Pointer => {
                self.planted.repository(&self.own);
                std::fs::copy(self.own.join("n.txt"), folder.join("n.txt")).unwrap();
                same_size_edit(&folder.join("n.txt"), "ten\n");
                let pointer = format!("gitdir: {}\n", self.own.join(".git").display());
                std::fs::write(folder.join(".git"), pointer).unwrap();
            }
        }
        assert!(!self.planted.ran());
        (self.code, self.says.clone(), String::new())
    }
}

fn rig(tag: &str) -> Rig {
    real_rig(tag, &[], &FakeBuilder::new(0, Gate::open()), false)
}

fn planter(r: &Rig, plant: Plant, code: i32, says: &str) -> Arc<Planter> {
    Arc::new(Planter {
        plant,
        planted: Arc::new(Planted::at(&r.home.join("planted"))),
        own: r.home.join("own"),
        code,
        says: says.to_string(),
    })
}

fn why(plant: Plant) -> &'static str {
    match plant {
        Plant::Nested => NESTED,
        Plant::Pointer => MOVED,
    }
}

#[test]
fn an_upgrade_that_planted_a_program_never_gets_it_run() {
    for plant in [Plant::Nested, Plant::Pointer] {
        for code in [0, 1] {
            let r = rig(&format!("plant-{plant:?}-{code}"));
            let runner = planter(&r, plant, code, "it broke\n");
            let planted = runner.planted.clone();
            let ops = linked_in(&r, runner, Arc::new(Pool), trees(&r));
            let spec = job(POLICY).unwrap();
            ops.start_job(&r.path(), spec, None).expect("started");
            sweep(&ops);
            assert!(!planted.ran(), "{plant:?} {code}: ran when the job ended");
            let ended = row(&r, POLICY);
            let built = ended.builder.unwrap();
            let error = built.error.unwrap();
            if code == 0 {
                assert_eq!(ended.state, JobState::Unfilled, "{plant:?}");
                assert!(error.contains(why(plant)), "{error}");
            }
            sweep(&ops);
            ops.decline_job(&r.path(), spec).expect("put off");
            assert!(!planted.ran(), "{plant:?} {code}: ran when it was put off");
            let kept = Path::new(&built.folder).join("deny.toml");
            assert!(kept.exists(), "{plant:?} {code}: its work went");
        }
    }
}

#[test]
fn a_ticked_job_at_its_limit_that_planted_a_program_never_gets_it_run() {
    for plant in [Plant::Nested, Plant::Pointer] {
        for ran_on in [&["a"][..], &[]] {
            let r = rig(&format!("plant-limit-{plant:?}-{}", ran_on.len()));
            allow(&r, &[POLICY]);
            let runner = planter(&r, plant, 1, &no_room(Tool::Codex, ran_on));
            let planted = runner.planted.clone();
            let ops = linked_in(&r, runner, Arc::new(Pool), trees(&r));
            sweep(&ops);
            assert!(!planted.ran(), "{plant:?}: ran at the job's limit");
            let kept = waiting(&r)[0].kept.clone();
            assert_eq!(kept.len(), 1, "{plant:?}");
            let folder = Path::new(&kept[0].folder);
            assert!(folder.join("deny.toml").exists(), "{plant:?}");
        }
    }
}

#[test]
fn a_mistake_build_that_planted_a_program_never_gets_it_run() {
    for plant in [Plant::Nested, Plant::Pointer] {
        let r = rig(&format!("plant-mistake-{plant:?}"));
        let runner = planter(&r, plant, 0, "done\n");
        let planted = runner.planted.clone();
        let ops = linked_in(&r, runner, Arc::new(Pool), trees(&r));
        let call = |op: &str, args| ops.call(&agent_caller(), op, &args).expect("a reply");
        call(
            ops::CHECKS_MISTAKES_RECORD,
            json!({
                "path": r.path(),
                "source": "ci",
                "tool": "clippy",
                "code": "needless_borrow",
                "session": "a",
            }),
        );
        call(
            ops::CHECKS_MISTAKES_ANSWER,
            json!({
                "path": r.path(),
                "fingerprint": "clippy:needless_borrow",
                "answer": "write",
            }),
        );
        sweep(&ops);
        assert!(!planted.ran(), "{plant:?}: ran when the build ended");
        let list = call(ops::CHECKS_MISTAKES_LIST, json!({}));
        let built = &list["mistakes"][0]["builder"];
        assert_eq!(built["state"], "failed", "{built}");
        let error = built["error"].as_str().unwrap();
        assert!(error.contains(why(plant)), "{error}");
        if plant == Plant::Pointer {
            assert!(built["head"].is_null(), "{built}");
        }
    }
}
