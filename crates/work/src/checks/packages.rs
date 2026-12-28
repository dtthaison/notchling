use std::collections::BTreeMap;

use super::build_files::{is_build_file, MAKEFILES};
use super::files::Files;
use super::model::Stack;

const C_FILES: &[&str] = &["c", "cc", "cpp", "cxx", "h", "hh", "hpp", "hxx"];
const OTHER_CODE: &[&str] = &[
    "rs", "go", "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "dart", "swift", "kt", "java", "m",
    "mm",
];
const VENDORED: &[&str] = &[
    "third_party",
    "third-party",
    "thirdparty",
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

fn vendored(path: &str) -> bool {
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

fn find_c(found: &mut Vec<Package>, paths: &[&str], has: &dyn Fn(&str) -> bool) {
    let own: Vec<&str> = paths
        .iter()
        .copied()
        .filter(|p| !is_fixture(p) && !vendored(p) && !app_runner(p, has))
        .collect();
    let coded = |kinds: &[&str]| -> Vec<&str> {
        own.iter()
            .copied()
            .filter(|p| extension(p).is_some_and(|e| kinds.contains(&e)))
            .collect()
    };
    let (c_files, other_files) = (coded(C_FILES), coded(OTHER_CODE));
    if c_files.is_empty() {
        return;
    }
    let mut builds: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for path in own.iter().copied().filter(|p| is_build_file(base(p))) {
        builds.entry(parent(path)).or_default().push(path);
    }
    let mut roots: Vec<&str> = Vec::new();
    for (dir, mut markers) in builds {
        if roots.iter().any(|root| under(dir, root)) {
            continue;
        }
        let count = |files: &[&str]| files.iter().filter(|p| under(p, dir)).count();
        let sources = count(&c_files);
        if sources == 0 {
            continue;
        }
        markers.sort_by_key(|p| (MAKEFILES.contains(&base(p)), *p));
        let Some(marker) = markers.first() else {
            continue;
        };
        let task_runner = MAKEFILES.contains(&base(marker))
            && found.iter().any(|p| p.dir == dir || under(&p.dir, dir));
        if task_runner && sources <= count(&other_files) {
            continue;
        }
        roots.push(dir);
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
