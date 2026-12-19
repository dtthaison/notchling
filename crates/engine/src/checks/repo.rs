use std::path::{Path, PathBuf};

const MAX_CONFIG: u64 = 256 * 1024;

pub fn github_slug(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = if let Some(rest) = url.strip_prefix("git@github.com:") {
        rest
    } else {
        let after = url.split_once("://").map(|(_, r)| r)?;
        let after = after.rsplit_once('@').map_or(after, |(_, r)| r);
        let (host, path) = after.split_once('/')?;
        let host = host.split(':').next()?;
        if !host.eq_ignore_ascii_case("github.com") {
            return None;
        }
        path
    };
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let mut parts = rest.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    if parts.next().is_some() || owner.is_empty() || name.is_empty() {
        return None;
    }
    Some(format!("{owner}/{name}"))
}

pub fn origin_in(config: &str) -> Option<String> {
    let mut in_origin = false;
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_origin = line.replace(' ', "") == "[remote\"origin\"]";
            continue;
        }
        if !in_origin {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == "url" {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_CONFIG {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn common_dir(root: &Path) -> Option<PathBuf> {
    let dot = root.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = read_small(&dot)?;
    let gitdir = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
    let gitdir = if gitdir.is_absolute() {
        gitdir
    } else {
        root.join(gitdir)
    };
    match read_small(&gitdir.join("commondir")) {
        Some(common) => {
            let common = PathBuf::from(common.trim());
            Some(if common.is_absolute() {
                common
            } else {
                gitdir.join(common)
            })
        }
        None => Some(gitdir),
    }
}

pub fn main_root(path: &Path) -> Option<PathBuf> {
    let mut at = path.to_path_buf();
    loop {
        let dot = at.join(".git");
        if dot.is_dir() {
            return Some(at);
        }
        if dot.is_file() {
            let common = common_dir(&at)?;
            let common = std::fs::canonicalize(&common).unwrap_or(common);
            return match common.file_name().and_then(|n| n.to_str()) {
                Some(".git") => common.parent().map(Path::to_path_buf),
                _ => Some(at),
            };
        }
        if !at.pop() {
            return None;
        }
    }
}

pub fn repo_dir(path: &Path) -> Option<PathBuf> {
    let mut at = path.to_path_buf();
    loop {
        if std::fs::symlink_metadata(at.join(".git")).is_ok() {
            return std::fs::canonicalize(common_dir(&at)?).ok();
        }
        if !at.pop() {
            return None;
        }
    }
}

pub fn repo_of(root: &Path) -> Option<String> {
    let config = read_small(&common_dir(root)?.join("config"))?;
    github_slug(&origin_in(&config)?)
}

pub fn is_repo_key(project: &str) -> bool {
    let Some((owner, name)) = project.split_once('/') else {
        return false;
    };
    let part = |p: &str| {
        !p.is_empty()
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    part(owner) && part(name) && owner != "." && owner != ".."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worktree_resolves_to_its_main_project() {
        let base = std::env::temp_dir().join(format!("nl-repo-main-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let main = base.join("app");
        let common = main.join(".git");
        let gitdir = common.join("worktrees").join("w1");
        std::fs::create_dir_all(&gitdir).unwrap();
        std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
        let tree = main.join(".claude").join("worktrees").join("w1");
        std::fs::create_dir_all(tree.join("src")).unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
        let main = std::fs::canonicalize(&main).unwrap();
        let found = main_root(&tree.join("src")).map(|p| std::fs::canonicalize(p).unwrap());
        assert_eq!(found, Some(main.clone()));
        let found = main_root(&main.join("src")).map(|p| std::fs::canonicalize(p).unwrap());
        assert_eq!(found, Some(main));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_worktree_and_its_main_share_one_repo_dir() {
        let base = std::env::temp_dir().join(format!("nl-repo-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let main = base.join("app");
        let gitdir = main.join(".git").join("worktrees").join("w1");
        std::fs::create_dir_all(&gitdir).unwrap();
        std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
        let tree = base.join("w1");
        std::fs::create_dir_all(tree.join("src")).unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
        let other = base.join("other");
        std::fs::create_dir_all(other.join(".git")).unwrap();
        let common = std::fs::canonicalize(main.join(".git")).unwrap();
        assert_eq!(repo_dir(&main), Some(common.clone()));
        assert_eq!(repo_dir(&tree.join("src")), Some(common));
        assert_ne!(repo_dir(&other), repo_dir(&main));
        std::fs::write(
            tree.join(".git"),
            format!("gitdir: {}\n", base.join("missing").display()),
        )
        .unwrap();
        assert_eq!(repo_dir(&tree), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn slugs_from_every_remote_form() {
        let cases = [
            ("git@github.com:me/app.git", Some("me/app")),
            ("https://github.com/me/app", Some("me/app")),
            ("https://github.com/me/app.git/", Some("me/app")),
            ("ssh://git@github.com/me/app.git", Some("me/app")),
            (
                "https://x-access-token:abc@github.com/me/app.git",
                Some("me/app"),
            ),
            ("https://gitlab.com/me/app.git", None),
            ("https://github.com/me", None),
            ("https://github.com/me/app/tree/main", None),
        ];
        for (url, want) in cases {
            assert_eq!(github_slug(url).as_deref(), want, "{url}");
        }
    }

    #[test]
    fn origin_from_config_and_worktree() {
        let config = "[core]\n\tbare = false\n[remote \"upstream\"]\n\turl = git@github.com:them/app.git\n[remote \"origin\"]\n\turl = git@github.com:me/app.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n";
        assert_eq!(
            origin_in(config).as_deref(),
            Some("git@github.com:me/app.git")
        );
        let dir = std::env::temp_dir().join(format!("nl-checks-repo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let main = dir.join("main");
        let tree = dir.join("tree");
        let meta = main.join(".git").join("worktrees").join("tree");
        std::fs::create_dir_all(&meta).unwrap();
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(main.join(".git").join("config"), config).unwrap();
        std::fs::write(meta.join("commondir"), "../..\n").unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", meta.display())).unwrap();
        assert_eq!(repo_of(&main).as_deref(), Some("me/app"));
        assert_eq!(repo_of(&tree).as_deref(), Some("me/app"));
        assert_eq!(repo_of(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(is_repo_key("me/app"));
        assert!(!is_repo_key("/Users/me/app"));
        assert!(!is_repo_key("C:/work"));
        assert!(!is_repo_key("c:/app"));
        assert!(!is_repo_key("C:\\work\\app"));
        assert!(!is_repo_key(&["..", "app"].join("/")));
        assert!(!is_repo_key("me/app/x"));
        assert!(is_repo_key("my-org/app.rs"));
    }
}
