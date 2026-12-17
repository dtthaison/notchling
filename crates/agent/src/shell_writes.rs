use crate::auto_hard_ask::forms;
use crate::auto_shell::name_of;
use crate::shell_paths::{unresolved, write_targets, Walk};
use crate::shell_split::split;
use regex::Regex;
use std::path::Path;
use std::sync::OnceLock;

const COPIES: &[&str] = &["cp", "mv", "ln", "install", "ditto", "rsync", "scp"];
const TOUCHES: &[&str] = &["tee", "touch", "truncate"];
const CLONE_VALUES: &[&str] = &[
    "-b",
    "--branch",
    "-o",
    "--origin",
    "--depth",
    "-c",
    "--config",
    "--reference",
    "--separate-git-dir",
    "-u",
    "--upload-pack",
    "--template",
    "--filter",
    "-j",
    "--jobs",
];
const REDIRECT: &str = r#">{1,2}\|?\s*([^\s;&|<>()]+)"#;

fn redirects(part: &str) -> Vec<String> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    let Some(re) = RE.get_or_init(|| Regex::new(REDIRECT).ok()).as_ref() else {
        return Vec::new();
    };
    re.captures_iter(part)
        .filter_map(|caps| caps.get(1))
        .map(|m| m.as_str().trim_matches(['"', '\'']).to_string())
        .filter(|target| !target.is_empty() && target != "/dev/null")
        .collect()
}

fn base_name(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
}

fn copy_targets(name: &str, args: &[String]) -> Vec<String> {
    let plain = args
        .iter()
        .filter(|a| !a.starts_with('-'))
        .collect::<Vec<_>>();
    if TOUCHES.contains(&name) {
        return plain.into_iter().cloned().collect();
    }
    if name == "sed"
        && args
            .iter()
            .any(|a| a.starts_with("-i") || a == "--in-place")
    {
        return plain.into_iter().skip(1).cloned().collect();
    }
    if !COPIES.contains(&name) {
        return Vec::new();
    }
    let Some((dest, sources)) = plain.split_last() else {
        return Vec::new();
    };
    let mut out = vec![dest.to_string()];
    for source in sources {
        out.push(format!(
            "{}/{}",
            dest.trim_end_matches('/'),
            base_name(source)
        ));
    }
    out
}

fn clone_dir(name: &str, args: &[String]) -> Vec<String> {
    if name != "git" {
        return Vec::new();
    }
    let Some(at) = args.iter().position(|a| a == "clone") else {
        return Vec::new();
    };
    let mut rest = Vec::new();
    let mut i = at + 1;
    while let Some(arg) = args.get(i) {
        if CLONE_VALUES.contains(&arg.as_str()) {
            i += 2;
            continue;
        }
        if !arg.starts_with('-') {
            rest.push(arg.clone());
        }
        i += 1;
    }
    match rest.as_slice() {
        [_, dir, ..] => vec![dir.clone()],
        [url] => vec![base_name(url).trim_end_matches(".git").to_string()],
        _ => Vec::new(),
    }
}

fn not_folder_or_above(form: &str, folder: Option<&str>) -> bool {
    !matches!(form.trim_end_matches('/'), "" | "." | "..")
        && folder.is_none_or(|folder| {
            folder != form && !folder.starts_with(&format!("{}/", form.trim_end_matches('/')))
        })
}

pub(crate) fn writes_of(command: &str, folder: Option<&Path>) -> Vec<String> {
    let parsed = split(command);
    let mut walk = Walk::new(folder);
    let home = folder.map(|f| f.to_string_lossy().to_lowercase());
    let mut out = Vec::new();
    for (index, raw) in parsed.commands.iter().enumerate() {
        let cmd = walk.expand(raw);
        let dir = walk.dir();
        let dir = dir.as_deref();
        let mut targets = parsed
            .parts
            .get(index)
            .map(|part| redirects(part))
            .unwrap_or_default();
        if let Some((head, args)) = cmd.words.split_first() {
            let name = name_of(head);
            targets.extend(write_targets(&name, args));
            targets.extend(copy_targets(&name, args));
            targets.extend(clone_dir(&name, args));
        }
        for target in targets.iter().filter(|t| !unresolved(t)) {
            out.extend(
                forms(dir, target)
                    .into_iter()
                    .filter(|form| not_folder_or_above(form, home.as_deref())),
            );
        }
        if !walk.step(&cmd) {
            break;
        }
    }
    out
}

#[cfg(test)]
#[path = "shell_writes_tests.rs"]
mod tests;
