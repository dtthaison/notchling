use super::*;
use crate::bots_fence::{install, BotRunFence, BOT_RUN_NOT_LISTED, BOT_RUN_NO_SECRETS};
use crate::vault_caller::Processes;
use std::path::Path;

const RUN: u32 = 40;
const OWN_SESSION: u32 = 50;

struct OneRun(PathBuf);

impl Processes for OneRun {
    fn parent(&self, _: u32) -> Option<u32> {
        None
    }

    fn name(&self, _: u32) -> Option<String> {
        None
    }

    fn cwd(&self, pid: u32) -> Option<PathBuf> {
        (pid == RUN).then(|| self.0.clone())
    }

    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_path_buf())
    }
}

#[test]
fn the_daemon_opens_only_the_listed_ops_to_a_bots_run() {
    let _turn = crate::slots_turn_tests::slots_turn();
    let (_root, layout, w) = wired("fence-list");
    let sessions = Arc::new(Mutex::new(json!([])));
    let daemon = w.ops(&layout, sessions, FirstScan::open(), Duration::ZERO);
    let homes = notchling_work::bots::personal::home::homes_root(&layout.data_dir);
    let home = homes.join("personal").join("assistant");
    std::fs::create_dir_all(&home).unwrap();
    let run = OneRun(home);
    install(BotRunFence::of(&layout.data_dir, Arc::new(run)));
    let ask = |pid: u32, op: &str| {
        let caller = Caller {
            tier: Tier::Agent,
            client: ClientKind::Cli,
            peer: None,
            pid: Some(pid),
        };
        daemon.may_call(&caller, op)
    };
    for (op, why) in [
        (ops::SESSIONS_LIST, BOT_RUN_NOT_LISTED),
        (ops::SESSIONS_MESSAGE, BOT_RUN_NOT_LISTED),
        (ops::SESSIONS_HISTORY, BOT_RUN_NOT_LISTED),
        (ops::SEARCH_QUERY, BOT_RUN_NOT_LISTED),
        (ops::PAGES_FIND, BOT_RUN_NOT_LISTED),
        (ops::EVENTS_SUBSCRIBE, BOT_RUN_NOT_LISTED),
        (ops::VAULT_LIST, BOT_RUN_NO_SECRETS),
    ] {
        let refused = ask(RUN, op).expect_err(op);
        assert_eq!(refused.code, ErrorCode::Forbidden, "{op}");
        assert_eq!(refused.data.unwrap()["reason"], why, "{op}");
        assert!(ask(OWN_SESSION, op).is_ok(), "{op}");
    }
    assert!(ask(RUN, ops::BOTS_TURNS).is_ok());
}
