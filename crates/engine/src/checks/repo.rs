use super::config::CONFIG_PATH;
use crate::forge::{links, RepoId};
use std::path::{Path, PathBuf};

const MAX_CONFIG: u64 = 256 * 1024;

pub fn github_slug(url: &str) -> Option<String> {
    let url = url.trim();
    let path = links::remote_path(url)?.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    RepoId::parse(url)
        .ok()
        .map(|repo| repo.slug())
        .filter(|slug| slug == path)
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
    if let Some((_, main)) = std::fs::canonicalize(path)
        .ok()
        .and_then(|real| linked_worktree(&real))
    {
        return Some(main);
    }
    let mut at = path.to_path_buf();
    loop {
        let dot = at.join(".git");
        if dot.is_dir() || dot.is_file() {
            return Some(at);
        }
        if !at.pop() {
            return None;
        }
    }
}

fn linked_worktree(real: &Path) -> Option<(PathBuf, PathBuf)> {
    let (top, meta) = real.ancestors().find_map(|at| {
        let meta = std::fs::symlink_metadata(at.join(".git")).ok()?;
        Some((at, meta))
    })?;
    if !meta.is_file() {
        return None;
    }
    let common = linked_common(top, &top.join(".git"))?;
    if common.file_name().and_then(|n| n.to_str()) != Some(".git") || is_bare(&common) {
        return None;
    }
    let main = common.parent()?;
    std::fs::symlink_metadata(main.join(".git"))
        .is_ok_and(|m| m.is_dir())
        .then(|| (top.to_path_buf(), main.to_path_buf()))
}

fn is_bare(common: &Path) -> bool {
    let Some(config) = read_small(&common.join("config")) else {
        return false;
    };
    let mut in_core = false;
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_core = line.eq_ignore_ascii_case("[core]");
        } else if let Some((key, value)) = line.split_once('=').filter(|_| in_core) {
            if key.trim().eq_ignore_ascii_case("bare") {
                return value.trim().eq_ignore_ascii_case("true");
            }
        }
    }
    false
}

fn in_main(real: &Path) -> Option<(PathBuf, PathBuf)> {
    let (top, main) = linked_worktree(real)?;
    let inside = real.strip_prefix(&top).ok()?;
    let same = main.components().chain(inside.components()).collect();
    Some((main, same))
}

pub fn place_in_main(folder: &Path) -> Option<PathBuf> {
    in_main(&std::fs::canonicalize(folder).ok()?).map(|(_, same)| same)
}

pub fn project_root(folder: &Path) -> PathBuf {
    let real = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let Some((main, same)) = in_main(&real) else {
        return real;
    };
    if same.is_dir() {
        same
    } else if real.join(CONFIG_PATH).is_file() {
        real
    } else {
        main
    }
}

pub fn repo_dir(path: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let home = home.map(|h| std::fs::canonicalize(h).unwrap_or_else(|_| h.to_path_buf()));
    let mut at = std::fs::canonicalize(path).ok()?;
    loop {
        if home.as_ref().is_some_and(|h| h.starts_with(&at)) {
            return None;
        }
        let dot = at.join(".git");
        if let Ok(meta) = std::fs::symlink_metadata(&dot) {
            if meta.is_dir() {
                return Some(dot);
            }
            if !meta.is_file() {
                return None;
            }
            return linked_common(&at, &dot);
        }
        if !at.pop() {
            return None;
        }
    }
}

fn linked_common(at: &Path, dot: &Path) -> Option<PathBuf> {
    let text = read_small(dot)?;
    let gitdir = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
    let gitdir = std::fs::canonicalize(at.join(gitdir)).ok()?;
    let list = gitdir.parent()?;
    if list.file_name().and_then(|n| n.to_str()) != Some("worktrees") {
        return None;
    }
    let common = list.parent()?.to_path_buf();
    let back = read_small(&gitdir.join("gitdir"))?;
    let back = std::fs::canonicalize(gitdir.join(back.trim())).ok()?;
    (back == dot).then_some(common)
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
#[path = "repo_project_tests.rs"]
mod repo_project_tests;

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
        std::fs::write(
            gitdir.join("gitdir"),
            format!("{}\n", tree.join(".git").display()),
        )
        .unwrap();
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
        std::fs::write(
            gitdir.join("gitdir"),
            format!("{}\n", tree.join(".git").display()),
        )
        .unwrap();
        let other = base.join("other");
        std::fs::create_dir_all(other.join(".git")).unwrap();
        let common = std::fs::canonicalize(main.join(".git")).unwrap();
        assert_eq!(repo_dir(&main, None), Some(common.clone()));
        assert_eq!(repo_dir(&tree.join("src"), None), Some(common.clone()));
        assert_ne!(repo_dir(&other, None), repo_dir(&main, None));
        assert_eq!(repo_dir(&tree.join("src"), Some(&tree)), None);
        assert_eq!(repo_dir(&tree, Some(&tree.join("src"))), None);
        assert_eq!(repo_dir(&tree, Some(&other)), Some(common));
        let fake = base.join("fake");
        std::fs::create_dir_all(&fake).unwrap();
        std::fs::write(fake.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
        assert_eq!(repo_dir(&fake, None), None);
        let own = fake.join("own").join("worktrees").join("w1");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("commondir"), format!("{}\n", common_of(&main))).unwrap();
        std::fs::write(
            own.join("gitdir"),
            format!("{}\n", fake.join(".git").display()),
        )
        .unwrap();
        std::fs::write(fake.join(".git"), format!("gitdir: {}\n", own.display())).unwrap();
        assert_ne!(repo_dir(&fake, None), repo_dir(&main, None));
        #[cfg(unix)]
        {
            let linked = base.join("linked");
            std::fs::create_dir_all(&linked).unwrap();
            std::os::unix::fs::symlink(main.join(".git"), linked.join(".git")).unwrap();
            assert_eq!(repo_dir(&linked, None), None);
        }
        std::fs::write(
            tree.join(".git"),
            format!("gitdir: {}\n", base.join("missing").display()),
        )
        .unwrap();
        assert_eq!(repo_dir(&tree, None), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    fn common_of(main: &Path) -> String {
        main.join(".git").display().to_string()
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
    fn a_remote_reads_the_same_through_both() {
        let parsed = |url| RepoId::parse(url).ok().map(|repo| repo.slug());
        let same = [
            ("git@github.com:o/n.git", Some("o/n")),
            ("git@github.com:o/n", Some("o/n")),
            ("https://github.com/o/n", Some("o/n")),
            ("https://github.com/o/n.git", Some("o/n")),
            ("https://GitHub.com/o/n", Some("o/n")),
            ("https://github.com/o/n/", Some("o/n")),
            ("https://github.com/o/n.git/", Some("o/n")),
            ("https://someone@github.com/o/n", Some("o/n")),
            ("https://someone:secret@github.com/o/n.git", Some("o/n")),
            ("ssh://git@github.com/o/n", Some("o/n")),
            ("ssh://git@github.com:22/o/n", Some("o/n")),
            ("https://gitlab.com/o/n", None),
            ("git@gitlab.com:o/n", None),
            ("https://github.com/o/n/x", None),
            ("https://github.com//n", None),
            ("git@github.com:/n", None),
            ("/Users/me/o/n", None),
            ("file:///Users/me/o/n", None),
            ("../o/n", None),
        ];
        for (url, want) in same {
            assert_eq!(github_slug(url).as_deref(), want, "{url}");
            assert_eq!(parsed(url).as_deref(), want, "{url}");
        }
        let only_the_forge = [
            "someone@github.com:o/n",
            "github.com:o/n",
            "git@GitHub.com:o/n",
            "git@ssh.github.com:o/n",
            "ssh://git@ssh.github.com:443/o/n",
            "https://acme.ghe.com/o/n",
            "https://github.com//o/n",
            "git@github.com:/o/n",
            "https://github.com/o/n/.git",
            "https://github.com/o/n?tab=readme",
        ];
        for url in only_the_forge {
            assert_eq!(github_slug(url), None, "{url}");
            assert_eq!(parsed(url).as_deref(), Some("o/n"), "{url}");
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
