use super::{find, Cand, Deps, Roles, Verdict};

pub(super) type Chosen = Result<(Cand, Vec<String>), Option<Vec<String>>>;

#[derive(Default)]
pub(super) struct Room {
    open: Vec<(String, String, String)>,
    full: Vec<String>,
}

impl Room {
    pub(super) fn offer(&mut self, pick: (String, String, String)) {
        self.open.push(pick);
    }

    pub(super) fn refuse(&mut self, why: String) {
        self.full.push(why);
    }

    pub(super) fn note(&mut self, chosen: Chosen) -> Chosen {
        let notes = match &chosen {
            Ok((cand, _)) if cand.verdict == Verdict::Room => {
                let tool = cand.tool.raw().to_string();
                let pick = (tool, cand.model.clone(), cand.effort.clone());
                self.open.push(pick);
                return chosen;
            }
            Ok((_, notes)) | Err(Some(notes)) => notes,
            Err(None) => return chosen,
        };
        for note in notes {
            if !self.full.contains(note) {
                self.full.push(note.clone());
            }
        }
        chosen
    }
}

pub type WithRoom = Result<Vec<(String, String, String)>, Vec<String>>;

pub fn with_room(role: &str, roles: &Roles, deps: &Deps) -> WithRoom {
    ask_with_room(role, roles, deps).0
}

pub fn ask_with_room(role: &str, roles: &Roles, deps: &Deps) -> (WithRoom, bool) {
    let found = find(role, roles, deps);
    let room = match found.room.open.is_empty() && !found.room.full.is_empty() {
        true => Err(found.room.full),
        false => Ok(found.room.open),
    };
    (room, found.waits)
}

#[cfg(test)]
mod tests {
    use super::super::quota_tests::{card, codex, put, room, set, setup, NOW};
    use super::*;
    use crate::delegate::options::Tool;
    use crate::delegate::pool::{Pool, PoolAccount};
    use crate::delegate::test_support::Rig;
    use crate::providers::usage::Reached;
    use serde_json::json;
    use std::sync::Arc;
    use std::time::Instant;

    struct Seats(Vec<Tool>, f64);

    impl Pool for Seats {
        fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
            let seat = PoolAccount {
                id: "a".into(),
                label: "a".into(),
                reachable: true,
                session: Some(self.1),
                ..PoolAccount::default()
            };
            self.0.contains(&tool).then_some(seat).into_iter().collect()
        }
    }

    fn all_full(picks: &str) -> Rig {
        let mut rig = setup();
        rig.deps.agy_binary = Some("agy".into());
        let mut store =
            crate::settings::Settings::open(&rig.deps.settings_file().unwrap()).unwrap();
        store.set("costPicks", json!(picks)).unwrap();
        store.set("delegateClaudeAccounts", json!(["a"])).unwrap();
        let mut agy = card();
        for pool in ["Gemini Models", "Claude and GPT models"] {
            set(&mut agy, pool, "Week", 100.0);
        }
        put(&rig, "antigravity", &agy);
        put(&rig, "codex", &codex(Some(Reached::Limit)));
        rig.deps.pool = Some(Arc::new(Seats(vec![Tool::Claude], 100.0)));
        rig
    }

    fn asked(rig: &Rig) -> Result<Vec<(String, String, String)>, Vec<String>> {
        assert!(rig.deps.quota.as_ref().is_some_and(|s| s.now() == NOW));
        with_room("code", &Roles::load(None), &rig.deps)
    }

    const EVERY: &str = "code.codex=gpt-6-sol high; code.agy=gemini-4-hydrogen high; \
                         code.claude=opus high";

    #[test]
    fn a_role_whose_models_are_all_full_says_so_for_each() {
        let rig = all_full(EVERY);
        let why = asked(&rig).unwrap_err();
        for model in ["gpt-6-sol: ", "gemini-4-hydrogen: ", "opus: "] {
            assert!(why.iter().any(|w| w.starts_with(model)), "{why:?}");
        }
        assert!(!find("code", &Roles::load(None), &rig.deps).picks.is_empty());
    }

    #[test]
    fn only_a_model_with_room_is_offered() {
        let mut rig = all_full(EVERY);
        rig.deps.pool = Some(Arc::new(Seats(vec![Tool::Claude], 5.0)));
        let picks = asked(&rig).unwrap();
        assert_eq!(picks, [("claude".into(), "opus".into(), "high".into())]);
    }

    #[test]
    fn a_role_blocked_by_its_accounts_alone_is_full_too() {
        let mut rig = all_full(EVERY);
        put(&rig, "antigravity", &room());
        put(&rig, "codex", &codex(None));
        let every = vec![Tool::Codex, Tool::Agy, Tool::Claude];
        rig.deps.pool = Some(Arc::new(Seats(every, 100.0)));
        assert!(find("code", &Roles::load(None), &rig.deps).picks.is_empty());
        let why = asked(&rig).unwrap_err();
        assert_eq!(why.len(), 3, "{why:?}");
        assert!(why.iter().all(|w| w.ends_with(": no account has room")));
    }

    #[test]
    fn tools_that_are_off_are_not_full() {
        let rig = all_full(EVERY);
        let file = rig.deps.settings_file().unwrap();
        let mut store = crate::settings::Settings::open(&file).unwrap();
        for key in ["delegateCodex", "delegateAgy", "delegateClaude"] {
            store.set(key, json!(false)).unwrap();
        }
        assert_eq!(asked(&rig), Ok(Vec::new()));
    }
}
