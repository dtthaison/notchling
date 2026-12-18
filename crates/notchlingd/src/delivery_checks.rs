use notchling_engine::checks::approvals::{Approval, Approvals};
use notchling_engine::checks::config as checks_config;
use notchling_engine::checks::repo::{main_root, repo_of};
use notchling_engine::delivery::check_names::{self, Cache, Scan, Unverifiable, Verdict};
use notchling_engine::delivery::checkout_git::{self, Git, Seen};
use notchling_engine::delivery::config::{self as delivery_config, Config};
use notchling_engine::delivery::from_checks::{self, folder_key, Inputs, Resolved, Why};
use notchling_engine::github::Repo;
use std::path::Path;
use std::sync::OnceLock;

pub(crate) fn absolute(folder: &str) -> bool {
    let key = folder_key(folder);
    let bytes = key.as_bytes();
    let drive =
        bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/';
    (key.starts_with('/') || drive) && !key.split('/').any(|part| part == "..")
}

pub(crate) struct Disk<'a> {
    pub slug_of: &'a dyn Fn(&Path) -> Option<String>,
    pub main_of: &'a dyn Fn(&Path) -> Option<String>,
    pub real_of: &'a dyn Fn(&Path) -> Option<String>,
}

pub(crate) fn folder_for(
    approvals: &[Approval],
    repo: &str,
    disk: &Disk<'_>,
) -> Result<String, Why> {
    let mut folders: Vec<String> = approvals.iter().map(|a| a.project.clone()).collect();
    folders.sort();
    folders.dedup();
    let mut seen = false;
    let mut elsewhere = false;
    for folder in folders {
        if !absolute(&folder) {
            continue;
        }
        let path = Path::new(&folder);
        let Some(slug) = (disk.slug_of)(path) else {
            continue;
        };
        if !slug.eq_ignore_ascii_case(repo) {
            continue;
        }
        seen = true;
        let (Some(real), Some(main)) = ((disk.real_of)(path), (disk.main_of)(path)) else {
            continue;
        };
        if folder_key(&real) != folder_key(&main) {
            continue;
        }
        if folder_key(&real) == folder_key(&folder) {
            return Ok(folder);
        }
        elsewhere = true;
    }
    Err(if elsewhere {
        Why::OtherPath
    } else if seen {
        Why::NoMainCheckout
    } else {
        Why::NoFolder
    })
}

fn disk_main(path: &Path) -> Option<String> {
    let main = main_root(path)?;
    let main = std::fs::canonicalize(&main).unwrap_or(main);
    Some(main.display().to_string())
}

fn disk_real(path: &Path) -> Option<String> {
    std::fs::canonicalize(path)
        .ok()
        .map(|p| p.display().to_string())
}

pub(crate) fn resolve(data_dir: &Path, repo: &Repo) -> Resolved {
    let approvals = Approvals::new(data_dir).all();
    resolve_with(&approvals, &repo.full()).1
}

pub(crate) fn resolve_with(approvals: &[Approval], repo: &str) -> (Result<String, Why>, Resolved) {
    let disk = Disk {
        slug_of: &repo_of,
        main_of: &disk_main,
        real_of: &disk_real,
    };
    let found = folder_for(approvals, repo, &disk);
    let loaded = found
        .as_ref()
        .ok()
        .map(|f| checks_config::load(Path::new(f)));
    let resolved = from_checks::resolve(&Inputs {
        folder: found.as_deref().ok(),
        missing: found.as_ref().err().copied(),
        checks: loaded.as_ref(),
        approvals,
    });
    (found, resolved)
}

pub(crate) fn status_value(resolved: &Resolved) -> serde_json::Value {
    let mut value = serde_json::to_value(&resolved.sources).unwrap_or(serde_json::Value::Null);
    for (key, names) in [("checksPr", &resolved.pr), ("checksTrain", &resolved.train)] {
        if let (Some(names), Some(row)) = (names, value.get_mut(key)) {
            row["names"] = serde_json::json!(names);
        }
    }
    value
}

pub(crate) fn local(data_dir: &Path, repo: &Repo) -> (Option<String>, Resolved) {
    let approvals = Approvals::new(data_dir).all();
    let (found, resolved) = resolve_with(&approvals, &repo.full());
    (found.ok(), resolved)
}

pub(crate) fn local_config(folder: &Path) -> Option<Config> {
    let path = folder.join(".notchling").join("delivery.json");
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > delivery_config::MAX_BYTES as u64 {
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    delivery_config::parse_lenient(&text).ok()
}

fn workflow_cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(Cache::new)
}

pub(crate) fn fresh_look<'a>(
    git: &'a dyn Git,
    default_branch: &'a str,
) -> impl Fn(&Path) -> Seen + 'a {
    move |root: &Path| checkout_git::look(git, root, default_branch)
}

pub(crate) fn verdict(
    look: &dyn Fn(&Path) -> Seen,
    folder: Option<&str>,
    config: &Config,
    resolved: &Resolved,
    default_branch: &str,
) -> (Verdict, Option<String>) {
    let Some(folder) = folder else {
        return (Verdict::Unverifiable(Unverifiable::NoCheckout), None);
    };
    let root = Path::new(folder);
    let seen = look(root);
    if let Err(why) = seen.state {
        return (Verdict::Unverifiable(why), seen.remote_at);
    }
    let workflows = match workflow_cache().scan(root) {
        Scan::Read(workflows) => workflows,
        Scan::Unreadable => {
            return (
                Verdict::Unverifiable(Unverifiable::WorkflowsUnreadable),
                seen.remote_at,
            )
        }
        Scan::Unparsable(file) => {
            return (
                Verdict::Unverifiable(Unverifiable::WorkflowUnparsable { file }),
                seen.remote_at,
            )
        }
    };
    let found = check_names::unknown(
        config,
        &workflows,
        resolved.pr.as_deref().unwrap_or_default(),
        resolved.train.as_deref().unwrap_or_default(),
        default_branch,
    );
    (Verdict::Checked(found), seen.remote_at)
}

pub(crate) fn verdict_values(verdict: &Verdict) -> Vec<(&'static str, serde_json::Value)> {
    match verdict {
        Verdict::Checked(found) => {
            let mut out = vec![("unknownChecks", serde_json::json!(found.unknown))];
            if !found.unsure.is_empty() {
                out.push(("unsureChecks", serde_json::json!(found.unsure)));
            }
            out
        }
        Verdict::Unverifiable(why) => vec![("checksUnverifiable", serde_json::json!(why))],
    }
}

pub(crate) fn applied(data_dir: &Path, repo: &Repo, mut config: Config) -> (Config, Resolved) {
    let mut resolved = resolve(data_dir, repo);
    from_checks::apply(&mut config, &mut resolved);
    (config, resolved)
}

#[cfg(test)]
#[path = "delivery_checks_tests.rs"]
mod delivery_checks_tests;
