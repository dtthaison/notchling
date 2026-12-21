use std::path::PathBuf;

use super::files::{DiskFiles, Files, MemFiles};
use super::model::{ItemState, Scorecard, Stack};
use super::*;

#[cfg(unix)]
#[test]
fn a_fifo_is_never_read_and_never_blocks() {
    use std::os::unix::ffi::OsStrExt;
    let root = temp("fifo");
    let fifo = root.join("Cargo.toml");
    let name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap_or_default();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    assert!(DiskFiles::new(&root).read("Cargo.toml", 100).is_none());
}

#[test]
fn dot_and_empty_parts_are_refused() {
    let root = temp("dots");
    std::fs::write(root.join("a.txt"), "x").ok();
    let files = DiskFiles::new(&root);
    assert!(files.read("a.txt", 10).is_some());
    for bad in ["./a.txt", "/a.txt", "x/../a.txt", ""] {
        assert!(files.read(bad, 10).is_none(), "{bad}");
    }
}

fn card(files: &[(&str, &str)]) -> Scorecard {
    scan("demo", &MemFiles::new(files), &NoSpawn)
}

fn state(card: &Scorecard, id: &str) -> Option<ItemState> {
    card.layers
        .iter()
        .flat_map(|l| l.items.iter())
        .find(|i| i.item == id)
        .map(|i| i.state)
}

fn packages(card: &Scorecard) -> Vec<(String, Stack)> {
    card.packages
        .iter()
        .map(|p| (p.path.clone(), p.stack))
        .collect()
}

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    dir
}

#[cfg(unix)]
#[test]
fn a_symlink_out_of_the_root_and_a_symlinked_folder_are_never_read() {
    let base = temp("links");
    let root = base.join("repo");
    let outside = base.join("outside");
    std::fs::create_dir_all(root.join("src")).ok();
    std::fs::create_dir_all(&outside).ok();
    std::fs::write(outside.join("secret.toml"), "[package]\nsecret = 1\n").ok();
    std::fs::write(root.join("src/lib.rs"), "#[test]\nfn t() {}\n").ok();
    std::os::unix::fs::symlink(outside.join("secret.toml"), root.join("Cargo.toml")).ok();
    std::os::unix::fs::symlink(&outside, root.join("linked")).ok();
    std::os::unix::fs::symlink(root.join("src/lib.rs"), root.join("inside.rs")).ok();
    let files = DiskFiles::new(&root);
    assert!(files.read("src/lib.rs", 100).is_some());
    assert_eq!(files.read("Cargo.toml", 100), None);
    assert_eq!(files.read("linked/secret.toml", 100), None);
    assert_eq!(files.read("inside.rs", 100), None);
    let listed = files.list().paths;
    assert_eq!(listed, vec!["src/lib.rs".to_string()]);
}

#[test]
fn a_js_workspace_root_is_not_a_package() {
    let npm = card(&[
        (
            "package.json",
            "{\n  \"private\": true,\n  \"workspaces\": [\"packages/*\"]\n}\n",
        ),
        ("packages/a/package.json", "{ \"name\": \"a\" }\n"),
        ("packages/a/src/a.test.ts", "test('a', () => {});\n"),
    ]);
    assert_eq!(
        packages(&npm),
        vec![("packages/a".to_string(), Stack::TypeScript)]
    );
    assert_eq!(state(&npm, "unit"), Some(ItemState::Present));
    let pnpm = card(&[
        ("package.json", "{ \"private\": true }\n"),
        ("pnpm-workspace.yaml", "packages:\n  - apps/*\n"),
        ("apps/web/package.json", "{ \"name\": \"web\" }\n"),
    ]);
    assert_eq!(
        packages(&pnpm),
        vec![("apps/web".to_string(), Stack::TypeScript)]
    );
    let single = card(&[("package.json", "{ \"name\": \"one\" }\n")]);
    assert_eq!(
        packages(&single),
        vec![(".".to_string(), Stack::TypeScript)]
    );
}

#[test]
fn an_xcode_project_inside_a_flutter_or_react_native_package_is_not_a_swift_package() {
    let found = card(&[
        ("apps/flutter/pubspec.yaml", "name: phone\n"),
        ("apps/flutter/ios/Runner.xcodeproj/project.pbxproj", "{}\n"),
        (
            "apps/flutter/macos/Runner.xcodeproj/project.pbxproj",
            "{}\n",
        ),
        ("rn/package.json", "{ \"name\": \"rn\" }\n"),
        ("rn/ios/Rn.xcodeproj/project.pbxproj", "{}\n"),
        ("mac/Mac.xcodeproj/project.pbxproj", "{}\n"),
    ]);
    assert_eq!(
        packages(&found),
        vec![
            ("apps/flutter".to_string(), Stack::Dart),
            ("mac".to_string(), Stack::Swift),
            ("rn".to_string(), Stack::TypeScript),
        ]
    );
}

#[test]
fn root_dot_folder_configs_count_for_nested_packages() {
    let found = card(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
        (".cargo/mutants.toml", "timeout = 60\n"),
        ("crates/a/Cargo.toml", "[package]\nname = \"a\"\n"),
        ("crates/b/Cargo.toml", "[package]\nname = \"b\"\n"),
        ("apps/phone/pubspec.yaml", "name: phone\n"),
        (
            ".fvm/fvm_config.json",
            "{ \"flutterSdkVersion\": \"3.24.0\" }\n",
        ),
    ]);
    let mutation = found
        .layers
        .iter()
        .flat_map(|l| l.items.iter())
        .find(|i| i.item == "mutation")
        .cloned()
        .unwrap_or_else(|| panic!("no mutation item"));
    assert_eq!(mutation.packages_with, Some(2), "{mutation:?}");
    assert_eq!(mutation.evidence[0].file, ".cargo/mutants.toml");
    let pin = found
        .packages
        .iter()
        .find(|p| p.path == "apps/phone")
        .and_then(|p| p.items.iter().find(|i| i.item == "toolchain-pin"))
        .map(|i| i.state);
    assert_eq!(pin, Some(ItemState::Present));
}
