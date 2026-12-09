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

fn marker_stack(path: &str, files: &dyn Files) -> Option<(String, Stack)> {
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
        "package.json" => Stack::TypeScript,
        "pyproject.toml" | "setup.py" | "setup.cfg" => Stack::Python,
        "go.mod" => Stack::Go,
        "pubspec.yaml" => Stack::Dart,
        "Package.swift" => Stack::Swift,
        "project.pbxproj" if parent(path).ends_with(".xcodeproj") => {
            return Some((parent(&dir).to_string(), Stack::Swift));
        }
        _ => return None,
    };
    Some((dir, stack))
}

pub fn find(paths: &[String], files: &dyn Files) -> Vec<Package> {
    let mut found: Vec<Package> = Vec::new();
    for path in paths {
        if is_fixture(path) {
            continue;
        }
        let Some((dir, stack)) = marker_stack(path, files) else {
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
