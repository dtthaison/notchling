use super::*;
use crate::delegate::options::Tool;
use crate::delegate::test_support::{rig, scratch};
use crate::tools::acp::fake::FakeSpawner as AcpFake;

fn cargo_worktree(at: &Path) {
    std::fs::create_dir_all(at.join("crates/app/src")).unwrap();
    std::fs::write(at.join(".git"), "gitdir: /elsewhere/.git/worktrees/w\n").unwrap();
    std::fs::write(at.join("Cargo.toml"), "[workspace]\n").unwrap();
    std::fs::write(at.join("crates/app/Cargo.toml"), "[package]\n").unwrap();
}

fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap()
}

#[test]
fn each_worktree_gets_its_own_folder_under_the_shared_root() {
    let base = scratch("build-target");
    let (one, two) = (base.join("one"), base.join("two"));
    cargo_worktree(&one);
    cargo_worktree(&two);
    let root = Path::new("/shared");
    let a = dir_in(root, &one).unwrap();
    let b = dir_in(root, &two).unwrap();
    assert_ne!(a, b);
    assert_eq!(a.parent(), Some(root));
    assert_eq!(b.parent(), Some(root));
    assert_eq!(a, root.join(key(&real(&one))));
    assert!(a.file_name().unwrap().to_string_lossy().starts_with("one-"));
}

#[test]
fn a_folder_inside_a_worktree_shares_the_worktrees_folder() {
    let base = scratch("build-target-inner");
    let tree = base.join("tree");
    cargo_worktree(&tree);
    let root = Path::new("/shared");
    assert_eq!(dir_in(root, &tree.join("crates/app")), dir_in(root, &tree));
    assert_eq!(
        dir_in(root, &tree.join("crates/app/src")),
        dir_in(root, &tree)
    );
    assert_eq!(worktree_of(&real(&tree.join("crates/app"))), real(&tree));
}

#[test]
fn a_folder_with_no_cargo_manifest_gets_none() {
    let base = scratch("build-target-none");
    let plain = base.join("plain");
    std::fs::create_dir_all(plain.join("src")).unwrap();
    std::fs::create_dir_all(plain.join(".git")).unwrap();
    assert_eq!(dir_in(Path::new("/shared"), &plain), None);
    assert_eq!(dir_in(Path::new("/shared"), &plain.join("src")), None);
    assert_eq!(dir_in(Path::new("/shared"), &base.join("missing")), None);
}

#[test]
fn a_manifest_above_the_worktree_does_not_count() {
    let base = scratch("build-target-above");
    std::fs::write(base.join("Cargo.toml"), "[workspace]\n").unwrap();
    let tree = base.join("tree");
    std::fs::create_dir_all(tree.join(".git")).unwrap();
    assert_eq!(dir_in(Path::new("/shared"), &tree), None);
}

#[test]
fn the_key_is_a_plain_name_and_a_hash_of_the_whole_path() {
    let a = key(Path::new("/w/528 builder.checks"));
    assert!(a.starts_with("528-builder-checks-"));
    assert_eq!(a.len(), "528-builder-checks-".len() + HASH_BYTES * 2);
    assert_eq!(a, key(Path::new("/w/528 builder.checks")));
    assert_ne!(a, key(Path::new("/v/528 builder.checks")));
    let long = key(Path::new(&format!("/w/{}", "x".repeat(80))));
    assert_eq!(long.len(), NAME_CHARS + 1 + HASH_BYTES * 2);
    assert_eq!(key(Path::new("/")).len(), HASH_BYTES * 2);
}

#[test]
fn a_writing_claude_job_in_a_cargo_worktree_builds_in_its_own_folder() {
    let rig = rig(AcpFake::new());
    cargo_worktree(&rig.folder);
    let mut options = rig.options(Tool::Claude, "x");
    options.write = true;
    let spec = crate::delegate::claude_run::spec_with(
        &options,
        &rig.deps,
        PathBuf::from("/bin/claude"),
        Vec::new(),
    );
    let want = dir_in(&shared_root(), &rig.folder).map(|d| d.to_string_lossy().into_owned());
    assert!(want.is_some());
    assert!(spec.env.contains(&("CARGO_TARGET_DIR".to_string(), want)));
    assert!(spec
        .env
        .contains(&("CARGO_INCREMENTAL".to_string(), Some("0".to_string()))));
    options.write = false;
    let read = crate::delegate::claude_run::spec_with(
        &options,
        &rig.deps,
        PathBuf::from("/bin/claude"),
        Vec::new(),
    );
    assert!(read
        .env
        .iter()
        .all(|(k, _)| k != "CARGO_TARGET_DIR" && k != "CARGO_INCREMENTAL"));
}

#[test]
fn a_writing_codex_job_in_a_cargo_worktree_builds_in_its_own_folder() {
    let rig = rig(AcpFake::new());
    cargo_worktree(&rig.folder);
    let mut options = rig.options(Tool::Codex, "x");
    options.write = true;
    let spec = crate::delegate::codex_run::spec(
        &options,
        &rig.deps,
        Path::new("/fake/codex"),
        &rig.deps.codex_home,
    );
    let want = dir_in(&shared_root(), &rig.folder).map(|d| d.to_string_lossy().into_owned());
    assert!(want.is_some());
    assert!(spec.env.contains(&("CARGO_TARGET_DIR".to_string(), want)));
    assert!(spec
        .env
        .contains(&("CARGO_INCREMENTAL".to_string(), Some("0".to_string()))));
}

#[test]
fn a_writing_agy_job_in_a_cargo_worktree_builds_in_its_own_folder() {
    let rig = rig(AcpFake::new());
    cargo_worktree(&rig.folder);
    let mut options = rig.options(Tool::Agy, "x");
    options.write = true;
    let want = dir_in(&shared_root(), &rig.folder)
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap();
    let env = crate::delegate::agy_run::child_env(&options, &rig.deps);
    assert!(env.contains(&("CARGO_TARGET_DIR".to_string(), want)));
    assert!(env.contains(&("CARGO_INCREMENTAL".to_string(), "0".to_string())));
}

#[test]
fn a_build_folder_is_tagged_as_cargo_tags_its_own() {
    let base = scratch("build-target-tag");
    let tag = base.join("shared/one/CACHEDIR.TAG");
    create(&base.join("shared/one")).unwrap();
    let text = std::fs::read_to_string(&tag).unwrap();
    assert!(text.starts_with("Signature: 8a477f597d28d172789f06886806bc55\n"));
    std::fs::write(&tag, "cargo's own").unwrap();
    create(&base.join("shared/one")).unwrap();
    assert_eq!(std::fs::read_to_string(&tag).unwrap(), "cargo's own");
    std::fs::remove_file(&tag).unwrap();
    create(&base.join("shared/one")).unwrap();
    assert_eq!(std::fs::read_to_string(&tag).unwrap(), text);
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_the_build_folder_gets_no_tag() {
    let base = scratch("build-target-link");
    let (elsewhere, link) = (base.join("elsewhere"), base.join("own"));
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
    create(&link).unwrap();
    assert!(!elsewhere.join(TAG).exists());
}

#[cfg(unix)]
#[test]
fn the_shared_root_is_under_tmp_so_sandboxed_tools_can_write_it() {
    assert_eq!(shared_root(), PathBuf::from("/tmp/nl-target-delegate"));
}
