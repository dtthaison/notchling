use super::files::Files;
use super::model::Stack;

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
    found.sort();
    found
}

pub fn owner<'a>(path: &str, dirs: &[&'a str]) -> Option<&'a str> {
    dirs.iter()
        .filter(|d| under(path, d))
        .max_by_key(|d| d.len())
        .copied()
}
