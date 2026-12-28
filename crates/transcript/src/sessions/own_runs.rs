use std::path::{Path, PathBuf};

pub const VERIFY_ROOT: &str = "notchling-bots-verify";
pub const REVIEW_ROOT: &str = "notchling-bots-review";
pub const EVALS_ROOT: &str = "notchling-evals";

const TOKEN_LEN: usize = 32;
const EVAL_LEN: usize = 12;

pub fn judge_root(data: &Path) -> PathBuf {
    data.join("bots").join("judge")
}

pub fn member_root(data: &Path) -> PathBuf {
    data.join(notchling_core::cluster_db::CLUSTER_DIR)
        .join("bot-runs")
}

fn is_hex(part: &str, len: usize) -> bool {
    part.len() == len
        && part
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_token(part: &str) -> bool {
    is_hex(part, TOKEN_LEN)
}

fn is_trial(part: &str) -> bool {
    let Some((eval, trial)) = part.strip_prefix("ev_").and_then(|p| p.split_once('-')) else {
        return false;
    };
    let number = trial
        .strip_prefix("with-")
        .or_else(|| trial.strip_prefix("without-"));
    is_hex(eval, EVAL_LEN)
        && number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn in_a_run_root(folder: &str) -> bool {
    let mut parts = folder.split(['/', '\\']).filter(|part| !part.is_empty());
    while let Some(part) = parts.next() {
        let ours: fn(&str) -> bool = match part {
            VERIFY_ROOT | REVIEW_ROOT => is_token,
            EVALS_ROOT => is_trial,
            _ => continue,
        };
        return parts.next().is_some_and(ours);
    }
    false
}

fn in_the_data_folder(folder: &Path) -> bool {
    let names: Vec<&str> = folder
        .components()
        .rev()
        .take(4)
        .filter_map(|part| part.as_os_str().to_str())
        .collect();
    let depth = match names.as_slice() {
        [_, _, "homes", "bots"] | [_, "homes", "bot-runs", "cluster"] => 4,
        [_, "judge", "bots", ..] => 3,
        ["corrections", "checks", ..] => 2,
        _ => return false,
    };
    folder
        .ancestors()
        .nth(depth)
        .is_some_and(notchling_core::store::exists)
}

pub fn is_own_run(folder: &str) -> bool {
    in_a_run_root(folder) || in_the_data_folder(Path::new(folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn a_folder_notchling_made_for_a_bots_run_is_its_own() {
        for folder in [
            format!("/var/folders/x/T/{VERIFY_ROOT}/{TOKEN}/empty"),
            format!("/private/var/folders/x/T/{REVIEW_ROOT}/{TOKEN}/empty"),
            format!("/w/{VERIFY_ROOT}/{TOKEN}"),
            format!("C:\\Users\\me\\Temp\\{VERIFY_ROOT}\\{TOKEN}\\empty"),
        ] {
            assert!(is_own_run(&folder), "{folder}");
        }
    }

    #[test]
    fn a_folder_of_the_users_is_never_an_own_run() {
        for folder in [
            String::new(),
            "/work/app".to_string(),
            format!("/work/{VERIFY_ROOT}"),
            format!("/work/{VERIFY_ROOT}/src"),
            format!("/work/{VERIFY_ROOT}/{}", &TOKEN[1..]),
            format!("/work/{VERIFY_ROOT}/{}", TOKEN.to_uppercase()),
            format!("/work/my-{VERIFY_ROOT}/{TOKEN}"),
            format!("/work/{TOKEN}/empty"),
        ] {
            assert!(!is_own_run(&folder), "{folder}");
        }
    }

    const TRIAL: &str = "ev_0123456789ab-with-0";

    fn data(tag: &str, own: bool) -> notchling_core::testutil::TempDir {
        let tmp = notchling_core::testutil::TempDir::new(tag);
        if own {
            tmp.write(notchling_core::store::DB_NAME, "");
        }
        tmp
    }

    fn places(data: &std::path::Path) -> Vec<String> {
        [
            "bots/homes/personal/assistant",
            "bots/judge/j-0123456789abcdef",
            "cluster/bot-runs/homes/rmac-1-2-3",
            "checks/corrections",
        ]
        .iter()
        .map(|place| data.join(place).to_string_lossy().into_owned())
        .collect()
    }

    #[test]
    fn a_run_in_notchlings_data_folder_is_its_own() {
        let tmp = data("own-runs-data", true);
        for folder in places(tmp.root()) {
            assert!(is_own_run(&folder), "{folder}");
        }
    }

    #[test]
    fn the_same_names_in_a_folder_of_the_users_stay() {
        let tmp = data("own-runs-users", false);
        for folder in places(tmp.root()) {
            assert!(!is_own_run(&folder), "{folder}");
        }
    }

    #[test]
    fn a_session_to_follow_in_the_data_folder_stays() {
        let tmp = data("own-runs-follow", true);
        for place in [
            "",
            "bots",
            "bots/homes",
            "bots/homes/personal",
            "bots/homes/personal/assistant/work",
            "bots/worktrees/personal/app/item-1",
            "bots/replays/work/trees/item-1",
            "checks/worktrees/agent-rule-1",
            "checks",
        ] {
            let folder = tmp.root().join(place).to_string_lossy().into_owned();
            assert!(!is_own_run(&folder), "{folder}");
        }
    }

    #[test]
    fn a_trial_of_an_eval_is_its_own() {
        for folder in [
            format!("/var/folders/x/T/notchling-evals/{TRIAL}"),
            "/w/notchling-evals/ev_0123456789ab-without-12".to_string(),
        ] {
            assert!(is_own_run(&folder), "{folder}");
        }
        for folder in [
            "/work/notchling-evals".to_string(),
            "/work/notchling-evals/src".to_string(),
            "/work/notchling-evals/ev_0123456789ab".to_string(),
            "/work/notchling-evals/ev_0123456789ab-with-x".to_string(),
            "/work/notchling-evals/ev_0123-with-0".to_string(),
            format!("/work/my-notchling-evals/{TRIAL}"),
        ] {
            assert!(!is_own_run(&folder), "{folder}");
        }
    }
}
