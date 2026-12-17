use super::*;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn index(entries: &[(&str, u32, [u8; 20], u16)], extension: Option<&[u8; 4]>) -> Vec<u8> {
    let mut out = b"DIRC".to_vec();
    out.extend(2u32.to_be_bytes());
    out.extend((entries.len() as u32).to_be_bytes());
    for (path, mode, id, stage) in entries {
        let start = out.len();
        out.extend([0u8; 24]);
        out.extend(mode.to_be_bytes());
        out.extend([0u8; 12]);
        out.extend(id);
        let flags = (stage << 12) | path.len().min(0xfff) as u16;
        out.extend(flags.to_be_bytes());
        out.extend(path.as_bytes());
        let padded = (out.len() - start + 8) & !7;
        out.resize(start + padded, 0);
    }
    if let Some(name) = extension {
        out.extend(name);
        out.extend(4u32.to_be_bytes());
        out.extend([0u8; 4]);
    }
    out.extend([0u8; 20]);
    out
}

struct Fake {
    clean: Vec<&'static str>,
    present: Vec<&'static str>,
}

impl Tracked for Fake {
    fn clean(&self, file: &Path) -> bool {
        self.clean.iter().any(|c| Path::new(c) == file)
    }

    fn exists(&self, file: &Path) -> bool {
        self.clean
            .iter()
            .chain(&self.present)
            .any(|c| Path::new(c) == file)
    }
}

#[test]
fn running_a_file_needs_it_committed_and_unchanged() {
    let fake = Fake {
        clean: vec!["/w/p/tools/check.sh", "/w/p/Makefile", "/w/p/app.py"],
        present: vec!["/w/p/package.json", "/w/p/build.rs"],
    };
    let folder = Some(Path::new("/w/p"));
    let unclean = |command: &str| runs_unclean(command, folder, &fake);
    for command in [
        "bash tools/check.sh",
        "sh -x tools/check.sh",
        "./tools/check.sh",
        "make test",
        "python3 app.py",
        "cd tools && bash check.sh",
        "ls -la",
        "git status",
        "cargo fmt",
        "python3 -m pytest",
        "/usr/bin/env",
        "/bin/ls tools",
    ] {
        assert!(!unclean(command), "{command}");
    }
    for command in [
        "bash new.sh",
        "zsh tools/other.sh",
        "./run",
        "python3.12 job.py",
        "node tools/x.js",
        "ruby x.rb",
        "perl x.pl",
        "php x.php",
        "npm run build",
        "cargo test",
        "bash --rcfile rc.sh tools/check.sh",
        "node -r ./hook.js app.js",
        "make && bash out.sh",
    ] {
        assert!(unclean(command), "{command}");
    }
    assert!(runs_unclean("bash tools/check.sh", None, &fake));
    assert!(!runs_unclean("ls", None, &fake));
}

#[test]
fn hashes_match_git() {
    assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    assert_eq!(
        hex(&sha1(b"abc")),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
    assert_eq!(
        hex(&sha1(
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
        )),
        "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
    );
    assert_eq!(
        hex(&blob_id(b"")),
        "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
    );
    assert_eq!(
        hex(&blob_id(b"hello\n")),
        "ce013625030ba8dba906f756967f9e9ca394464a"
    );
}

#[test]
fn a_committed_unchanged_file_is_clean_and_anything_else_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::create_dir_all(root.join("tools")).unwrap();
    let script = b"echo hi\n";
    fs::write(root.join("tools/run.sh"), script).unwrap();
    fs::write(root.join("tools/new.sh"), b"echo new\n").unwrap();
    fs::write(root.join("both.sh"), b"x\n").unwrap();
    fs::write(
        root.join(".git/index"),
        index(
            &[
                ("both.sh", 0o100644, blob_id(b"x\n"), 2),
                ("both.sh", 0o100644, blob_id(b"y\n"), 3),
                ("tools/run.sh", 0o100755, blob_id(script), 0),
            ],
            None,
        ),
    )
    .unwrap();
    let git = GitIndex;
    assert!(git.clean(&root.join("tools/run.sh")));
    assert!(!git.clean(&root.join("tools/new.sh")));
    assert!(!git.clean(&root.join("both.sh")));
    assert!(!git.clean(&root.join("tools/missing.sh")));
    assert!(!git.clean(Path::new("tools/run.sh")));
    fs::write(root.join("tools/run.sh"), b"echo changed\n").unwrap();
    assert!(!git.clean(&root.join("tools/run.sh")));
    let outside = dir.path().join("loose.sh");
    fs::write(&outside, script).unwrap();
    assert!(!git.clean(&outside));
}

#[test]
fn a_worktree_index_is_found_through_the_git_file() {
    let dir = tempfile::tempdir().unwrap();
    let common = dir.path().join("main/.git/worktrees/w");
    fs::create_dir_all(&common).unwrap();
    let root = dir.path().join("w");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join(".git"), format!("gitdir: {}\n", common.display())).unwrap();
    fs::write(root.join("x.py"), b"print(1)\n").unwrap();
    fs::write(
        common.join("index"),
        index(&[("x.py", 0o100644, blob_id(b"print(1)\n"), 0)], None),
    )
    .unwrap();
    assert!(GitIndex.clean(&root.join("x.py")));
}

#[test]
fn an_unreadable_index_is_not_clean() {
    let id = blob_id(b"a\n");
    assert_eq!(
        entry_of(&index(&[("a", 0o100644, id, 0)], None), b"a"),
        Some(Some((0o100644, id)))
    );
    assert_eq!(
        entry_of(&index(&[("a", 0o100644, id, 0)], None), b"b"),
        Some(None)
    );
    assert_eq!(
        entry_of(&index(&[("a", 0o100644, id, 0)], Some(b"link")), b"a"),
        None
    );
    assert_eq!(
        entry_of(&index(&[("a", 0o100644, id, 0)], Some(b"TREE")), b"a"),
        Some(Some((0o100644, id)))
    );
    assert_eq!(entry_of(b"DIRC\0\0\0\x09\0\0\0\0", b"a"), None);
    assert_eq!(entry_of(b"nope", b"a"), None);
    let mut short = index(&[("a", 0o100644, id, 0)], None);
    short.truncate(40);
    assert_eq!(entry_of(&short, b"a"), None);
}

#[test]
fn version_4_paths_are_rebuilt_from_the_previous_one() {
    let first = blob_id(b"1\n");
    let second = blob_id(b"2\n");
    let mut out = b"DIRC".to_vec();
    out.extend(4u32.to_be_bytes());
    out.extend(2u32.to_be_bytes());
    for (strip, suffix, id) in [(0u8, "a/x.sh", first), (4u8, "y.sh", second)] {
        out.extend([0u8; 24]);
        out.extend(0o100644u32.to_be_bytes());
        out.extend([0u8; 12]);
        out.extend(id);
        out.extend(6u16.to_be_bytes());
        out.push(strip);
        out.extend(suffix.as_bytes());
        out.push(0);
    }
    out.extend([0u8; 20]);
    assert_eq!(entry_of(&out, b"a/y.sh"), Some(Some((0o100644, second))));
    assert_eq!(entry_of(&out, b"a/x.sh"), Some(Some((0o100644, first))));
}
