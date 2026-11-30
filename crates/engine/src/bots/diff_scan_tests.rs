use super::*;

fn entry(path: &str, status: char) -> Entry {
    Entry {
        path: path.into(),
        status,
        old_mode: if status == 'A' { "000000" } else { "100644" }.into(),
        new_mode: if status == 'D' { "000000" } else { "100644" }.into(),
        added: Some(3),
        deleted: Some(if status == 'M' { 1 } else { 0 }),
    }
}

fn zones() -> ZoneSet {
    ZoneSet::parse(
        r#"{"auto":["crates/app/**","docs/**"],"new_files_only":["apps/flutter/test/**"]}"#,
    )
    .unwrap()
}

fn run(entries: &[Entry], text: &str, named: &[String]) -> Vec<(Reason, Option<String>)> {
    let z = zones();
    scan(&Scan {
        entries,
        added_text: text,
        zones: Some(&z),
        named,
    })
    .into_iter()
    .map(|f| (f.reason, f.path))
    .collect()
}

#[test]
fn diff_scan_passes_a_small_change_in_the_zone() {
    let entries = [entry("crates/app/src/a.rs", 'M'), entry("docs/x.md", 'A')];
    assert!(run(&entries, "let a = 1;\n", &[]).is_empty());
}

#[test]
fn diff_scan_names_a_protected_path_unless_the_plan_did() {
    let entries = [entry("crates/engine/src/a.rs", 'M')];
    let got = run(&entries, "", &[]);
    assert_eq!(
        got,
        [(Reason::Protected, Some("crates/engine/src/a.rs".into()))]
    );
    assert!(run(&entries, "", &["crates/engine/src/a.rs".into()]).is_empty());
    let new_test = [entry("apps/flutter/test/a_test.dart", 'A')];
    assert!(run(&new_test, "", &[]).is_empty());
    let edit_test = [entry("apps/flutter/test/a_test.dart", 'M')];
    assert_eq!(run(&edit_test, "", &[]).len(), 1);
}

#[test]
fn diff_scan_refuses_fixed_paths_even_when_the_plan_names_them() {
    for path in [
        ".github/workflows/ci.yml",
        ".claude/settings.json",
        "AGENTS.md",
        "crates/app/AGENTS.md",
        ".mcp.json",
    ] {
        let entries = [entry(path, 'M')];
        let got = run(&entries, "", &[path.to_string()]);
        assert_eq!(got, [(Reason::Protected, Some(path.into()))], "{path}");
    }
}

#[test]
fn diff_scan_counts_lines_and_files() {
    let mut big = entry("docs/a.md", 'A');
    big.added = Some(401);
    assert_eq!(run(&[big], "", &[]), [(Reason::TooManyLines, None)]);
    let mut edge = entry("docs/a.md", 'M');
    edge.added = Some(200);
    edge.deleted = Some(200);
    assert!(run(&[edge], "", &[]).is_empty());
    let many: Vec<Entry> = (0..16)
        .map(|n| entry(&format!("docs/{n}.md"), 'A'))
        .collect();
    assert_eq!(run(&many, "", &[]), [(Reason::TooManyFiles, None)]);
    let fifteen: Vec<Entry> = (0..15)
        .map(|n| entry(&format!("docs/{n}.md"), 'A'))
        .collect();
    assert!(run(&fifteen, "", &[]).is_empty());
}

#[test]
fn diff_scan_refuses_binary_links_modes_submodules_and_lockfiles() {
    let mut binary = entry("docs/a.png", 'A');
    binary.added = None;
    binary.deleted = None;
    assert_eq!(
        run(&[binary], "", &[]),
        [(Reason::Binary, Some("docs/a.png".into()))]
    );
    let mut link = entry("docs/link", 'A');
    link.new_mode = "120000".into();
    assert_eq!(
        run(&[link], "", &[]),
        [(Reason::Link, Some("docs/link".into()))]
    );
    let mut exec = entry("docs/run.sh", 'A');
    exec.new_mode = "100755".into();
    assert_eq!(
        run(&[exec], "", &[]),
        [(Reason::ModeChange, Some("docs/run.sh".into()))]
    );
    let mut chmod = entry("docs/a.md", 'M');
    chmod.new_mode = "100755".into();
    assert_eq!(
        run(&[chmod], "", &[]),
        [(Reason::ModeChange, Some("docs/a.md".into()))]
    );
    let mut sub = entry("docs/vendor", 'A');
    sub.new_mode = "160000".into();
    assert_eq!(
        run(&[sub], "", &[]),
        [(Reason::Submodule, Some("docs/vendor".into()))]
    );
    let modules = entry("docs/.gitmodules", 'A');
    assert_eq!(run(&[modules], "", &[])[0].0, Reason::Submodule);
    for path in [
        "Cargo.lock",
        "apps/flutter/pubspec.lock",
        "docs/yarn.lock",
        "x/foo.lock",
    ] {
        let got = run(&[entry(path, 'M')], "", &[path.to_string()]);
        assert_eq!(got, [(Reason::Lockfile, Some(path.into()))], "{path}");
    }
}

#[test]
fn diff_scan_finds_secrets_in_added_text() {
    let entries = [entry("docs/a.md", 'A')];
    let key = format!("sk-ant-{}", "a1B2c3D4".repeat(4));
    assert_eq!(
        run(&entries, &format!("key = {key}\n"), &[]),
        [(Reason::Secret, None)]
    );
    let gh = format!("ghp_{}", "A1b2".repeat(8));
    assert_eq!(run(&entries, &gh, &[]), [(Reason::Secret, None)]);
    let pem = "-----BEGIN RSA PRIVATE KEY-----\nabc\n";
    assert_eq!(run(&entries, pem, &[]), [(Reason::Secret, None)]);
    assert_eq!(
        run(&entries, "let password = \"hunter2hunter2\";\n", &[]),
        [(Reason::Secret, None)]
    );
    assert!(run(&entries, "pub token: Option<String>,\n", &[]).is_empty());
}

#[test]
fn diff_scan_without_a_zone_file_protects_everything_not_named() {
    let entries = [entry("crates/app/src/a.rs", 'M')];
    let got: Vec<Reason> = scan(&Scan {
        entries: &entries,
        added_text: "",
        zones: None,
        named: &[],
    })
    .into_iter()
    .map(|f| f.reason)
    .collect();
    assert_eq!(got, [Reason::Protected]);
}
