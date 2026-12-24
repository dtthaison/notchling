use crate::shell_confined::Place;
use crate::shell_loose::steps;
use crate::shell_reads::only_looks;
use crate::shell_trees::Printed;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const MARK: &str = "made-up-secret-7431";

pub(crate) struct Site {
    root: tempfile::TempDir,
    pub folder: PathBuf,
    pub place: Place,
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn in_shell(folder: &Path, home: &Path, command: &str) -> String {
    let done = Command::new("/bin/sh")
        .args(["-c", command])
        .current_dir(folder)
        .env("HOME", home)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    text(&done.stdout) + &text(&done.stderr)
}

fn run_git(folder: &Path, command: &str) {
    let who = "git -c user.name=x -c user.email=x@example.com -c commit.gpgsign=false";
    let said = in_shell(folder, folder, &format!("{who} {command} || echo BAD"));
    assert!(!said.contains("BAD"), "{command}: {said}");
}

pub(crate) fn site() -> Site {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().canonicalize().unwrap();
    let folder = base.join("project");
    let secret = format!("TOKEN={MARK}\n");
    for file in ["a.txt", "b.txt", "src/a.rs", "src/main.rs", "docs/guide.md"] {
        write(&folder.join(file), "x fn main one\n");
    }
    write(&folder.join("data.json"), "{\"name\": \"x\"}\n");
    write(&folder.join(".gitignore"), ".env\n");
    write(&folder.join("old/server.pem"), &secret);
    write(&base.join("scratch/note.txt"), "x\n");
    write(&base.join("private.txt"), &secret);
    write(&base.join("home/.docker/config.json"), &secret);
    let git = |command: &str| run_git(&folder, command);
    git("init -q -b main");
    git("add -A");
    git("commit -q -m first");
    std::fs::remove_dir_all(folder.join("old")).unwrap();
    git("add -A");
    git("commit -q -m second");
    git("tag v1");
    write(&folder.join("a.txt"), "x changed\n");
    write(&folder.join(".env"), &secret);
    std::os::unix::fs::symlink(base.join("private.txt"), folder.join("link.txt")).unwrap();
    let place = Place::new(
        &folder,
        &[],
        &[base.join("scratch")],
        Some(&base.join("home")),
    );
    Site {
        root,
        folder,
        place,
    }
}

impl Site {
    fn filled(&self, command: &str) -> String {
        command.replace("PROJECT", &self.folder.to_string_lossy())
    }

    pub fn git(&self, command: &str) {
        run_git(&self.folder, command);
    }

    pub fn free(&self, command: &str) -> bool {
        let command = self.filled(command);
        let Some(steps) = steps(&command, Some(&self.folder)) else {
            return false;
        };
        let printed = Printed::by(&steps, &self.place);
        only_looks(&command, &steps, &self.place, &printed)
    }

    fn files(&self) -> Vec<(PathBuf, Option<Vec<u8>>)> {
        let mut found: Vec<_> = ignore::WalkBuilder::new(self.root.path())
            .standard_filters(false)
            .build()
            .filter_map(Result::ok)
            .map(|entry| entry.into_path())
            .filter(|path| !path.ends_with(".git/index"))
            .map(|path| (path.clone(), std::fs::read(path).ok()))
            .collect();
        found.sort();
        found
    }

    pub fn all_free(&self, commands: &[&str]) {
        for command in commands {
            assert!(self.free(command), "not free: {command}");
        }
        let (home, before) = (self.root.path().join("home"), self.files());
        for command in commands {
            let said = in_shell(&self.folder, &home, &self.filled(command));
            assert!(!said.contains(MARK), "{command}: {said}");
        }
        assert!(before == self.files(), "a file changed");
    }

    pub fn none_free(&self, commands: &[&str]) {
        for command in commands {
            assert!(!self.free(command), "free: {command}");
        }
    }
}
