use super::{repro_run, repro_scratch};
use crate::bots_recipe::CancelToken;
use crate::bots_verify::{Repro, ReproError, ReproRequest, Reproducer};
use crate::bots_verify_repro::real::{install_test, GitTrees};
use crate::bots_verify_repro::{MacReproducer, NoRemote, ReproWriter};
use notchling_engine::machines::process::ProcessRunner;
use notchling_work::checks::pids::Pids;
use notchling_work::checks::runner::sandbox_available;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

const SOURCE: &str =
    "#[test]\nfn repro_issue_9() {\n    assert_eq!(tiny::two(), 3, \"two is wrong\");\n}\n";

struct Gone(Vec<PathBuf>);

impl Drop for Gone {
    fn drop(&mut self) {
        for folder in &self.0 {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

struct Writes;

impl ReproWriter for Writes {
    fn enforced(&self) -> bool {
        true
    }

    fn write(
        &self,
        dir: &Path,
        test: &str,
        _: &str,
        _: Duration,
        _: &CancelToken,
    ) -> Result<(), ReproError> {
        install_test(dir, test, &json!({"source": SOURCE}).to_string())
    }
}

fn git(at: &Path, args: &[&str]) {
    let mut git = Command::new("git");
    notchling_platform::caller_env::pass_places(git.env_clear())
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", at)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(at)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args);
    let ran = git.output().unwrap();
    assert!(ran.status.success(), "{args:?} {ran:?}");
}

fn tiny_project(at: &Path) {
    for (file, text) in [
        (
            "Cargo.toml",
            "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "Cargo.lock",
            "version = 3\n\n[[package]]\nname = \"tiny\"\nversion = \"0.1.0\"\n",
        ),
        ("src/lib.rs", "pub fn two() -> u8 {\n    2\n}\n"),
        (
            "rust-toolchain.toml",
            include_str!("../../../../rust-toolchain.toml"),
        ),
    ] {
        let file = at.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let main = "refs/remotes/origin/main";
    for args in [
        &["init", "-q"][..],
        &["add", "--all"],
        &["commit", "-q", "--no-gpg-sign", "-m", "tiny"],
        &["update-ref", main, "HEAD"],
        &["symbolic-ref", "refs/remotes/origin/HEAD", main],
    ] {
        git(at, args);
    }
}

#[test]
fn a_reproduction_goes_the_whole_way_from_the_plain_temp_folder() {
    let home = std::env::var("HOME").unwrap_or_default();
    let there = |rel: &str| Path::new(&home).join(rel).exists();
    if !sandbox_available() || !there(".cargo/bin/cargo") || !there(".rustup/toolchains") {
        return;
    }
    let own = std::env::temp_dir().join(format!("nl-repro-way-{}", std::process::id()));
    let (project, data) = (own.join("project"), own.join("data"));
    let _gone = Gone(vec![own.clone(), repro_scratch(&data)]);
    tiny_project(&project);
    let reproducer = MacReproducer::new(
        Arc::new(GitTrees::new(Arc::new(ProcessRunner), own.join("trees"))),
        Arc::new(Writes),
        repro_run(&data, vec![data.clone()], Pids::of(Vec::new)),
        Arc::new(NoRemote),
    )
    .with_deadline(Duration::from_secs(180));
    let request = ReproRequest {
        pinned: false,
        project: "tiny".into(),
        repo: "owner/tiny".into(),
        root: project.to_string_lossy().into_owned(),
        number: 9,
        title: "two is wrong".into(),
        body: "two() should be 3".into(),
        on: String::new(),
    };
    let ran = reproducer.reproduce(&request, &CancelToken::new());
    let Ok(Repro::Reproduced { test, how }) = ran.as_ref().map(|ran| &ran.repro) else {
        panic!("{ran:?}");
    };
    assert_eq!(test, "repro_issue_9");
    assert!(how.contains("two is wrong"), "{how}");
}
