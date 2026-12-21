use std::fs;
use std::path::{Path, PathBuf};

const NO_ENGINE_WORDS: &[&str] = &["embed", "ptyhost"];

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn uses_engine(manifest: &str) -> bool {
    let mut section = "";
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line;
            continue;
        }
        let normal = section == "[dependencies]"
            || (section.starts_with("[target.") && section.ends_with(".dependencies]"));
        if normal && (line.starts_with("notchling-engine") || line.starts_with("notchling-work")) {
            return true;
        }
    }
    false
}

fn bin_paths(dir: &Path, manifest: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let main = dir.join("src/main.rs");
    if main.is_file() {
        paths.push(main);
    }
    if let Ok(entries) = fs::read_dir(dir.join("src/bin")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "rs") {
                paths.push(path);
            } else if path.join("main.rs").is_file() {
                paths.push(path.join("main.rs"));
            }
        }
    }
    let mut in_bin = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_bin = line == "[[bin]]";
            continue;
        }
        if !in_bin {
            continue;
        }
        if let Some(value) = line.strip_prefix("path") {
            let value = value
                .trim_start()
                .trim_start_matches('=')
                .trim()
                .trim_matches('"');
            let path = dir.join(value);
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    paths
}

#[test]
fn every_binary_over_the_engine_installs_its_words() {
    let mut missing = Vec::new();
    let mut checked = 0;
    let mut entries: Vec<PathBuf> = fs::read_dir(crates_dir())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for dir in entries {
        let Ok(manifest) = fs::read_to_string(dir.join("Cargo.toml")) else {
            continue;
        };
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        if NO_ENGINE_WORDS.contains(&name.as_str()) || !uses_engine(&manifest) {
            continue;
        }
        for path in bin_paths(&dir, &manifest) {
            let text = fs::read_to_string(&path).unwrap();
            if !text.contains("fn main(") {
                continue;
            }
            checked += 1;
            if !text.contains("words::install(") {
                missing.push(path.display().to_string());
            }
        }
    }
    assert!(checked >= 3, "found only {checked} binaries");
    assert!(
        missing.is_empty(),
        "these binaries render engine words but never call words::install: {missing:?}"
    );
}

#[test]
fn the_binaries_left_out_use_no_engine_words() {
    for name in NO_ENGINE_WORDS {
        let src = crates_dir().join(name).join("src");
        let mut stack = vec![src];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = fs::read_to_string(&path).unwrap();
                    assert!(
                        !text.contains("words::"),
                        "{} uses engine words, so its binary must call words::install",
                        path.display()
                    );
                }
            }
        }
    }
}
