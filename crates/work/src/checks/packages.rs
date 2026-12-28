use std::collections::{BTreeMap, BTreeSet};

use super::build_files::{is_build_file, MAKEFILES};
use super::files::Files;
use super::model::Stack;

const C_SOURCES: &[&str] = &["c", "cc", "cpp", "cxx"];
const OTHER_CODE: &[&str] = &[
    "rs", "go", "ts", "tsx", "js", "jsx", "mjs", "cjs", "vue", "svelte", "py", "ipynb", "dart",
    "swift", "kt", "kts", "java", "scala", "groovy", "clj", "m", "mm", "rb", "php", "pl", "lua",
    "ex", "exs", "erl", "hs", "ml", "cs", "zig", "nim", "cr", "jl", "r", "R", "f90", "sol",
];
const VENDORED: &[&str] = &[
    "vendor",
    "third_party",
    "third-party",
    "thirdparty",
    "3rdparty",
    "external",
    "extern",
    "deps",
    "subprojects",
];
const RUNNER_DIRS: &[&str] = &["android", "ios", "linux", "macos", "windows"];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Package {
    pub dir: String,
    pub stack: Stack,
    pub marker: String,
}

pub fn is_fixture(path: &str) -> bool {
    path.split('/')
        .any(|part| matches!(part, "fixtures" | "testdata" | "__fixtures__"))
}

pub fn parent(path: &str) -> &str {
    path.rfind('/').map(|i| &path[..i]).unwrap_or("")
}

pub fn base(path: &str) -> &str {
    path.rfind('/').map(|i| &path[i + 1..]).unwrap_or(path)
}

pub fn under(path: &str, dir: &str) -> bool {
    dir.is_empty()
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

fn workspace_root(path: &str, dir: &str, files: &dyn Files, has: &dyn Fn(&str) -> bool) -> bool {
    has(&join(dir, "pnpm-workspace.yaml"))
        || files
            .read(path, 64 * 1024)
            .is_some_and(|text| text.contains("\"workspaces\""))
}

fn inside_app_package(dir: &str, has: &dyn Fn(&str) -> bool) -> bool {
    if !matches!(base(dir), "ios" | "macos") {
        return false;
    }
    let app = parent(dir);
    has(&join(app, "pubspec.yaml")) || has(&join(app, "package.json"))
}

fn marker_stack(
    path: &str,
    files: &dyn Files,
    has: &dyn Fn(&str) -> bool,
) -> Option<(String, Stack)> {
    let name = base(path);
    let dir = parent(path).to_string();
    let stack = match name {
        "Cargo.toml" => {
            let text = files.read(path, 64 * 1024)?;
            if !text.lines().any(|l| l.trim() == "[package]") {
                return None;
            }
            Stack::Rust
        }
        "package.json" => {
            if workspace_root(path, &dir, files, has) {
                return None;
            }
            Stack::TypeScript
        }
        "pyproject.toml" | "setup.py" | "setup.cfg" => Stack::Python,
        "go.mod" => Stack::Go,
        "pubspec.yaml" => Stack::Dart,
        "Package.swift" => Stack::Swift,
        "project.pbxproj" if parent(path).ends_with(".xcodeproj") => {
            let folder = parent(&dir);
            if inside_app_package(folder, has) {
                return None;
            }
            return Some((folder.to_string(), Stack::Swift));
        }
        _ => return None,
    };
    Some((dir, stack))
}

pub fn extension(path: &str) -> Option<&str> {
    let (stem, extension) = base(path).rsplit_once('.')?;
    (!stem.is_empty() && !extension.is_empty()).then_some(extension)
}

pub fn vendored(path: &str) -> bool {
    parent(path).split('/').any(|part| VENDORED.contains(&part))
}

fn app_runner(path: &str, has: &dyn Fn(&str) -> bool) -> bool {
    let mut dir = parent(path);
    while !dir.is_empty() {
        if RUNNER_DIRS.contains(&base(dir)) {
            let app = parent(dir);
            if has(&join(app, "pubspec.yaml")) || has(&join(app, "package.json")) {
                return true;
            }
        }
        dir = parent(dir);
    }
    false
}

#[derive(Default)]
struct Folder<'a> {
    markers: Vec<&'a str>,
    c: usize,
    other: usize,
}

fn folders_above(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(parent(path)), |dir| {
        (!dir.is_empty()).then(|| parent(dir))
    })
}

fn find_c(found: &mut Vec<Package>, paths: &[&str], has: &dyn Fn(&str) -> bool) {
    let own: Vec<&str> = paths
        .iter()
        .copied()
        .filter(|p| !is_fixture(p) && !vendored(p) && !app_runner(p, has))
        .collect();
    let mut folders: BTreeMap<&str, Folder> = BTreeMap::new();
    for path in own.iter().copied().filter(|p| is_build_file(base(p))) {
        folders.entry(parent(path)).or_default().markers.push(path);
    }
    for path in &own {
        let Some(extension) = extension(path) else {
            continue;
        };
        let c = C_SOURCES.contains(&extension);
        if !c && !OTHER_CODE.contains(&extension) {
            continue;
        }
        for dir in folders_above(path) {
            if let Some(folder) = folders.get_mut(dir) {
                if c {
                    folder.c += 1;
                } else {
                    folder.other += 1;
                }
            }
        }
    }
    let mut roots: BTreeSet<&str> = BTreeSet::new();
    for (dir, folder) in folders {
        if folder.c <= folder.other || folders_above(dir).any(|above| roots.contains(above)) {
            continue;
        }
        let marker = folder
            .markers
            .into_iter()
            .min_by_key(|p| (MAKEFILES.contains(&base(p)), *p));
        let Some(marker) = marker else {
            continue;
        };
        roots.insert(dir);
        found.push(Package {
            dir: dir.to_string(),
            stack: Stack::C,
            marker: marker.to_string(),
        });
    }
}

pub fn find(paths: &[String], files: &dyn Files) -> Vec<Package> {
    let mut found: Vec<Package> = Vec::new();
    let mut sorted: Vec<&str> = paths.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    let has = |p: &str| sorted.binary_search(&p).is_ok();
    for path in paths {
        if is_fixture(path) {
            continue;
        }
        let Some((dir, stack)) = marker_stack(path, files, &has) else {
            continue;
        };
        if stack == Stack::Rust && base(&dir) == "fuzz" {
            continue;
        }
        if found.iter().any(|p| p.dir == dir && p.stack == stack) {
            continue;
        }
        found.push(Package {
            dir,
            stack,
            marker: path.clone(),
        });
    }
    find_c(&mut found, &sorted, &has);
    found.sort();
    found
}

pub fn owner<'a>(path: &str, dirs: &[&'a str]) -> Option<&'a str> {
    dirs.iter()
        .filter(|d| under(path, d))
        .max_by_key(|d| d.len())
        .copied()
}
