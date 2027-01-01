#![cfg(unix)]

use super::*;
use crate::bots_broker::tests::{caller, Tree};
use crate::op_kinds::known_ops;
use std::collections::HashMap;

const RUN: u32 = 40;
const CHILD: u32 = 41;
const GRANDCHILD: u32 = 42;
const NO_BOT: u32 = 43;
const FAR_RUN: u32 = 60;
const FAR_CHILD: u32 = 61;
const OWN_SESSION: u32 = 50;

struct Fenced {
    fence: BotRunFence,
    _root: tempfile::TempDir,
}

impl std::ops::Deref for Fenced {
    type Target = BotRunFence;

    fn deref(&self) -> &BotRunFence {
        &self.fence
    }
}

fn fence() -> Fenced {
    let root = tempfile::tempdir().expect("dir");
    let data = root.path().to_path_buf();
    let homes = homes_root(&data);
    let far = member_homes(&member_root(&data)).join("b1");
    let elsewhere = data.join("elsewhere");
    let tree = Tree {
        cwd: HashMap::from([
            (RUN, homes.join("personal").join("assistant")),
            (CHILD, elsewhere.clone()),
            (NO_BOT, homes.join("personal")),
            (FAR_RUN, far),
            (FAR_CHILD, elsewhere.clone()),
            (OWN_SESSION, elsewhere),
        ]),
        parent: HashMap::from([(CHILD, RUN), (GRANDCHILD, CHILD), (FAR_CHILD, FAR_RUN)]),
    };
    for run in [RUN, FAR_RUN] {
        std::fs::create_dir_all(&tree.cwd[&run]).expect("home");
    }
    Fenced {
        fence: BotRunFence::of(&data, Arc::new(tree)),
        _root: root,
    }
}

fn why(refused: &ApiError) -> Option<&str> {
    refused.data.as_ref()?.get("reason")?.as_str()
}

fn open_to(fence: &BotRunFence, pid: u32) -> Vec<&'static str> {
    let mut open = Vec::new();
    for op in known_ops() {
        match fence.check(&caller(pid, Tier::Agent), op) {
            Ok(()) => open.push(*op),
            Err(refused) => {
                let reasons = [BOT_RUN_NOT_LISTED, BOT_RUN_NO_SECRETS];
                assert!(reasons.map(Some).contains(&why(&refused)), "{op}");
                assert_eq!(refused.code, ErrorCode::Forbidden, "{op}");
            }
        }
    }
    open.sort_unstable();
    open
}

fn sorted(lists: &[&[&'static str]]) -> Vec<&'static str> {
    let mut all = lists.concat();
    all.sort_unstable();
    all
}

#[test]
fn a_bots_run_may_call_the_listed_ops_and_no_other() {
    let fence = fence();
    let bots = sorted(&[EVERY_RUN_OPS, PLAIN_OPS, MARKED_OPS]);
    assert!(bots.windows(2).all(|two| two[0] < two[1]), "{bots:?}");
    assert!(known_ops().len() > 10 * bots.len());
    for pid in [RUN, CHILD, GRANDCHILD] {
        assert_eq!(open_to(&fence, pid), bots, "{pid}");
    }
}

#[test]
fn a_run_whose_bot_is_not_known_here_may_only_do_what_every_run_needs() {
    let fence = fence();
    for pid in [FAR_RUN, FAR_CHILD, NO_BOT] {
        assert!(fence.in_bot_run(pid));
        assert_eq!(open_to(&fence, pid), sorted(&[EVERY_RUN_OPS]), "{pid}");
    }
}

#[test]
fn the_user_and_their_own_sessions_may_call_every_op() {
    let fence = fence();
    for op in known_ops() {
        assert!(fence.check(&caller(OWN_SESSION, Tier::Agent), op).is_ok());
        assert!(fence.check(&caller(RUN, Tier::App), op).is_ok());
    }
}

#[test]
fn an_op_no_one_has_heard_of_is_refused_to_a_bots_run() {
    let refused = fence()
        .check(&caller(RUN, Tier::Agent), "sessions.brand_new")
        .expect_err("not listed");
    assert_eq!(why(&refused), Some(BOT_RUN_NOT_LISTED));
}

#[test]
fn a_bots_run_may_ask_the_owner_and_wait_for_that_answer_only() {
    let fence = fence();
    for pid in [RUN, GRANDCHILD, FAR_RUN] {
        let asks: Vec<&str> = open_to(&fence, pid)
            .into_iter()
            .filter(|op| op.starts_with("ask."))
            .collect();
        assert_eq!(asks, [ops::ASK_OPEN, ops::ASK_WAIT], "{pid}");
    }
}
