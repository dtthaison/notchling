use std::path::Path;

use super::files::MAX_READ;

pub const MAKEFILES: [&str; 3] = ["GNUmakefile", "makefile", "Makefile"];
pub const CMAKE_LISTS: &str = "CMakeLists.txt";
pub const MESON_BUILD: &str = "meson.build";
pub const TEST_TARGETS: [&str; 2] = ["test", "check"];

const DIRECTIVES: &[&str] = &[
    "ifeq", "ifneq", "ifdef", "ifndef", "else", "endif", "include", "-include", "sinclude",
    "export", "unexport", "override", "vpath",
];
const TEST_DIRS: [&str; 3] = ["", "test", "tests"];

pub fn is_build_file(name: &str) -> bool {
    MAKEFILES.contains(&name) || name == CMAKE_LISTS || name == MESON_BUILD
}

pub fn uncommented<'a>(line: &'a str, marker: &str) -> &'a str {
    let mut from = 0;
    while let Some(at) = line[from..].find(marker) {
        let at = from + at;
        if marker != "#" || at == 0 || line[..at].ends_with(char::is_whitespace) {
            return &line[..at];
        }
        from = at + marker.len();
    }
    line
}

fn assignment(rule: &str) -> Option<usize> {
    let mut depth = 0u32;
    for (at, c) in rule.char_indices() {
        match c {
            '(' | '{' => depth += 1,
            ')' | '}' => depth = depth.saturating_sub(1),
            '=' if depth == 0 => return Some(at),
            _ => {}
        }
    }
    None
}

fn target_variable(after_colon: &str) -> bool {
    let rule = after_colon.split(';').next().unwrap_or("");
    let Some(at) = assignment(rule) else {
        return false;
    };
    let name = rule[..at].trim_end_matches(['+', '?', ':', '!']).trim();
    let mut words = name
        .split_whitespace()
        .filter(|w| !matches!(*w, "export" | "override" | "private"));
    words.next().is_some() && words.next().is_none()
}

pub fn make_targets(text: &str) -> Vec<(u32, &str)> {
    let mut out = Vec::new();
    let mut continued = false;
    let mut defines = 0u32;
    for (i, line) in text.lines().enumerate() {
        let inside = continued;
        continued = line.ends_with('\\');
        if inside || line.starts_with('\t') {
            continue;
        }
        let code = uncommented(line, "#").trim();
        match code.split_whitespace().find(|w| *w != "override") {
            Some("define") => {
                defines += 1;
                continue;
            }
            Some("endef") => {
                defines = defines.saturating_sub(1);
                continue;
            }
            Some(word) if DIRECTIVES.contains(&word) => continue,
            _ => {}
        }
        if defines > 0 {
            continue;
        }
        let Some((left, right)) = code.split_once(':') else {
            continue;
        };
        let right = right.trim_start_matches(':');
        if left.contains(['=', '(']) || right.starts_with('=') || target_variable(right) {
            continue;
        }
        out.extend(left.split_whitespace().map(|target| (i as u32 + 1, target)));
    }
    out
}

fn calls(line: &str, name: &str) -> bool {
    line.match_indices(name).any(|(at, _)| {
        let apart = !line[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.');
        apart && line[at + name.len()..].trim_start().starts_with('(')
    })
}

fn first_line(text: &str, wanted: impl Fn(&str) -> bool) -> Option<u32> {
    text.lines()
        .position(|line| wanted(uncommented(line, "#")))
        .map(|i| i as u32 + 1)
}

fn cmake_test(text: &str) -> Option<u32> {
    first_line(text, |line| {
        let line = line.to_ascii_lowercase();
        calls(&line, "add_test") || line.contains("_discover_tests(")
    })
}

fn cmake_testing_on(text: &str) -> bool {
    first_line(text, |line| {
        let line = line.to_ascii_lowercase();
        calls(&line, "enable_testing") || line.replace(' ', "").contains("include(ctest)")
    })
    .is_some()
}

fn meson_test(text: &str) -> Option<u32> {
    first_line(text, |line| calls(line, "test"))
}

pub fn test_declaration(name: &str, text: &str) -> Option<u32> {
    if MAKEFILES.contains(&name) {
        return make_targets(text)
            .into_iter()
            .find(|(_, target)| TEST_TARGETS.contains(target))
            .map(|(line, _)| line);
    }
    if name == CMAKE_LISTS || name.ends_with(".cmake") {
        return cmake_test(text);
    }
    if name == MESON_BUILD {
        return meson_test(text);
    }
    None
}

pub fn taken_in(name: &str, text: &str) -> Vec<String> {
    let call = match name {
        CMAKE_LISTS => "add_subdirectory",
        MESON_BUILD => "subdir",
        _ => return Vec::new(),
    };
    let code: Vec<&str> = text.lines().map(|line| uncommented(line, "#")).collect();
    let code = code.join("\n");
    let lower = code.to_ascii_lowercase();
    lower
        .match_indices(call)
        .filter_map(|(at, _)| {
            let apart = !lower[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.');
            let inside = code[at + call.len()..]
                .trim_start()
                .strip_prefix('(')?
                .trim_start();
            apart.then(|| folder_argument(inside))
        })
        .filter(|folder| !folder.is_empty())
        .collect()
}

fn folder_argument(inside: &str) -> String {
    let word = match inside.chars().next() {
        Some(quote @ ('"' | '\'')) => inside[1..].split(quote).next(),
        _ => inside
            .split(|c: char| c.is_whitespace() || c == ')' || c == ',')
            .next(),
    };
    let mut folder = word.unwrap_or("");
    for here in [
        "${CMAKE_CURRENT_SOURCE_DIR}/",
        "${CMAKE_CURRENT_LIST_DIR}/",
        "./",
    ] {
        folder = folder.strip_prefix(here).unwrap_or(folder);
    }
    folder.trim_end_matches('/').to_string()
}

fn read(folder: &Path, rel: &str) -> Option<String> {
    let buf = super::files::read_bytes_under(folder, rel, MAX_READ)?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn make_commands(folder: &Path) -> Vec<String> {
    let Some(name) = MAKEFILES.iter().find(|n| folder.join(n).is_file()) else {
        return Vec::new();
    };
    let text = read(folder, name).unwrap_or_default();
    let targets = make_targets(&text);
    let mut list = vec!["make".to_string()];
    for wanted in TEST_TARGETS {
        if targets.iter().any(|(_, target)| *target == wanted) {
            list.push(format!("make {wanted}"));
        }
    }
    list
}

fn cmake_commands(folder: &Path) -> Vec<String> {
    if !folder.join(CMAKE_LISTS).is_file() {
        return Vec::new();
    }
    let mut list = vec![
        "cmake -B build".to_string(),
        "cmake --build build".to_string(),
    ];
    if read(folder, CMAKE_LISTS).is_some_and(|text| cmake_testing_on(&text)) {
        list.push("ctest --test-dir build".to_string());
    }
    list
}

fn meson_commands(folder: &Path) -> Vec<String> {
    if !folder.join(MESON_BUILD).is_file() {
        return Vec::new();
    }
    let mut list = vec![
        "meson setup build".to_string(),
        "meson compile -C build".to_string(),
    ];
    let tested = TEST_DIRS.iter().any(|dir| {
        let rel = if dir.is_empty() {
            MESON_BUILD.to_string()
        } else {
            format!("{dir}/{MESON_BUILD}")
        };
        read(folder, &rel).is_some_and(|text| meson_test(&text).is_some())
    });
    if tested {
        list.push("meson test -C build".to_string());
    }
    list
}

pub fn commands(folder: &Path) -> Vec<String> {
    let mut list = make_commands(folder);
    list.extend(cmake_commands(folder));
    list.extend(meson_commands(folder));
    list
}

#[cfg(test)]
#[path = "build_files_tests.rs"]
mod tests;
