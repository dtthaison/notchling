use crate::auto_hard_ask::forms;
use crate::auto_shell::name_of;
use crate::shell_paths::{extracts, option_values, unresolved, write_targets, Walk};
use crate::shell_split::{split, Command};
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
const RSYNC_LONGS: &[&str] = &[
    "--rsh",
    "--filter",
    "--exclude",
    "--include",
    "--files-from",
    "--exclude-from",
    "--include-from",
    "--chmod",
    "--chown",
    "--log-file",
    "--log-file-format",
    "--partial-dir",
    "--temp-dir",
    "--backup-dir",
    "--suffix",
    "--compare-dest",
    "--copy-dest",
    "--link-dest",
    "--block-size",
    "--bwlimit",
    "--timeout",
    "--contimeout",
    "--port",
    "--password-file",
    "--max-size",
    "--min-size",
    "--max-delete",
    "--modify-window",
    "--remote-option",
    "--out-format",
    "--info",
    "--debug",
    "--iconv",
    "--usermap",
    "--groupmap",
    "--rsync-path",
    "--sockopts",
    "--address",
    "--outbuf",
    "--checksum-choice",
    "--compress-choice",
    "--compress-level",
    "--skip-compress",
    "--write-batch",
    "--only-write-batch",
    "--read-batch",
    "--protocol",
    "--checksum-seed",
];
const GIT_WRITES: &[&str] = &["pull", "merge", "apply", "am"];
const GIT_VALUES: &[&str] = &[
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--super-prefix",
];
const UNPACKERS: &[&str] = &[
    "gunzip",
    "unxz",
    "bunzip2",
    "unzstd",
    "unlzma",
    "uncompress",
];
const PACKERS: &[&str] = &[
    "gzip", "xz", "bzip2", "zstd", "lzma", "lz4", "pigz", "compress",
];
const PACKED: &[(&str, &str)] = &[
    (".tgz", ".tar"),
    (".gz", ""),
    (".xz", ""),
    (".bz2", ""),
    (".zst", ""),
    (".lzma", ""),
    (".lz4", ""),
    (".z", ""),
];
const REDIRECT: &str = r#">{1,2}\|?\s*([^\s;&|<>()]+)"#;
const HERE: &str = ".";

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

fn url_like(arg: &str) -> bool {
    arg.contains("://") || arg.starts_with('$')
}

fn url_name(url: &str) -> &str {
    if unresolved(url) {
        return "";
    }
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = rest.split(['?', '#']).next().unwrap_or("");
    match path.split_once('/') {
        Some((_, path)) => path.rsplit('/').next().unwrap_or(""),
        None => "",
    }
}

fn short_has(args: &[String], c: char) -> bool {
    args.iter()
        .any(|a| !a.starts_with("--") && a.starts_with('-') && a.contains(c))
}

fn plain_args(args: &[String], shorts: &[char], longs: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        i += 1;
        if arg == "--" {
            out.extend(args[i..].iter().cloned());
            break;
        }
        if arg.starts_with("--") {
            if longs.contains(&arg.as_str()) {
                i += 1;
            }
            continue;
        }
        if let Some(body) = arg.strip_prefix('-').filter(|b| !b.is_empty()) {
            if let Some((at, c)) = body.char_indices().find(|(_, c)| shorts.contains(c)) {
                if at + c.len_utf8() == body.len() {
                    i += 1;
                }
            }
            continue;
        }
        out.push(arg.clone());
    }
    out
}

fn copy_values(name: &str) -> (&'static [char], &'static [&'static str]) {
    match name {
        "cp" | "mv" | "ln" => (&['t', 'S'], &["--target-directory", "--suffix"]),
        "install" => (
            &['t', 'S', 'm', 'o', 'g'],
            &[
                "--target-directory",
                "--suffix",
                "--mode",
                "--owner",
                "--group",
            ],
        ),
        "rsync" => (&['e', 'f', 'T', 'B', 'M'], RSYNC_LONGS),
        "scp" => (&['P', 'i', 'o', 'F', 'c', 'l', 'S', 'J', 'D', 'X'], &[]),
        "ditto" => (&[], &["--arch", "--bom"]),
        _ => (&[], &[]),
    }
}

fn recursive(args: &[String]) -> bool {
    args.iter()
        .any(|a| matches!(a.as_str(), "--recursive" | "--archive"))
        || ['r', 'R', 'a'].iter().any(|c| short_has(args, *c))
}

#[derive(Default)]
struct Targets {
    files: Vec<String>,
    dirs: Vec<String>,
}

fn copies(name: &str, args: &[String], out: &mut Targets) {
    let (shorts, longs) = copy_values(name);
    let plain = plain_args(args, shorts, longs);
    let given = if matches!(name, "cp" | "mv" | "ln" | "install") {
        option_values(args, &['t'], &["--target-directory"]).pop()
    } else {
        None
    };
    let (dest, sources) = match given {
        Some(dest) => (dest, plain.as_slice()),
        None => match plain.split_last() {
            Some((dest, sources)) => (dest.clone(), sources),
            None => return,
        },
    };
    let whole = matches!(name, "rsync" | "ditto")
        || sources.iter().any(|source| {
            matches!(base_name(source), "." | "*") || source.ends_with('/') && recursive(args)
        });
    if whole {
        out.dirs.push(dest.clone());
    }
    out.files.push(dest.clone());
    for source in sources {
        out.files.push(format!(
            "{}/{}",
            dest.trim_end_matches('/'),
            base_name(source)
        ));
    }
}

fn in_dir(base: &str, name: &str) -> String {
    format!("{}/{name}", base.trim_end_matches('/'))
}

fn curl(args: &[String], out: &mut Targets) {
    out.files.extend(option_values(args, &['o'], &["--output"]));
    let base = option_values(args, &[], &["--output-dir"])
        .pop()
        .unwrap_or_else(|| HERE.to_string());
    let remote = args
        .iter()
        .any(|a| matches!(a.as_str(), "--remote-name" | "--remote-name-all"))
        || short_has(args, 'O');
    if !remote {
        return;
    }
    let header = args.iter().any(|a| a == "--remote-header-name") || short_has(args, 'J');
    for url in args.iter().filter(|a| url_like(a)) {
        match url_name(url) {
            name if header || name.is_empty() => out.dirs.push(base.clone()),
            name => out.files.push(in_dir(&base, name)),
        }
    }
}

fn wget(args: &[String], out: &mut Targets) {
    out.files.extend(option_values(
        args,
        &['o', 'a'],
        &["--output-file", "--append-output"],
    ));
    let named = option_values(args, &['O'], &["--output-document"]);
    if !named.is_empty() {
        out.files.extend(named);
        return;
    }
    let base = option_values(args, &['P'], &["--directory-prefix"])
        .pop()
        .unwrap_or_else(|| HERE.to_string());
    let deep = args.iter().any(|a| {
        matches!(
            a.as_str(),
            "-r" | "-m"
                | "-i"
                | "--recursive"
                | "--mirror"
                | "--content-disposition"
                | "--input-file"
        ) || a.starts_with("--input-file=")
    });
    if deep {
        out.dirs.push(base);
        return;
    }
    for url in args.iter().filter(|a| url_like(a)) {
        match url_name(url) {
            "" => out.dirs.push(base.clone()),
            name => out.files.push(in_dir(&base, name)),
        }
    }
}

fn gh(args: &[String], out: &mut Targets) {
    let plain = args
        .iter()
        .filter(|a| !a.starts_with('-'))
        .collect::<Vec<_>>();
    if plain.len() < 2 || plain[0] != "release" || plain[1] != "download" {
        return;
    }
    let named = option_values(args, &['O'], &["--output"]);
    if !named.is_empty() {
        out.files.extend(named);
        return;
    }
    out.dirs.push(
        option_values(args, &['D'], &["--dir"])
            .pop()
            .unwrap_or_else(|| HERE.to_string()),
    );
}

fn git(args: &[String], out: &mut Targets) {
    let mut base = HERE.to_string();
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        if GIT_VALUES.contains(&arg.as_str()) {
            if arg == "-C" {
                if let Some(dir) = args.get(i + 1) {
                    base = if dir.starts_with('/') {
                        dir.clone()
                    } else {
                        in_dir(&base, dir)
                    };
                }
            }
            i += 2;
            continue;
        }
        if arg.starts_with('-') {
            i += 1;
            continue;
        }
        if GIT_WRITES.contains(&arg.as_str()) {
            out.dirs.push(base);
        }
        return;
    }
}

fn unpacked(name: &str, args: &[String], out: &mut Targets) {
    let decompress = UNPACKERS.contains(&name)
        || PACKERS.contains(&name)
            && (short_has(args, 'd')
                || args
                    .iter()
                    .any(|a| a == "--decompress" || a == "--uncompress"));
    if !decompress
        || short_has(args, 'c')
        || args.iter().any(|a| a == "--stdout" || a == "--to-stdout")
    {
        return;
    }
    let named = if matches!(name, "zstd" | "unzstd") {
        option_values(args, &['o'], &[])
    } else {
        Vec::new()
    };
    if !named.is_empty() {
        out.files.extend(named);
        return;
    }
    for file in args.iter().filter(|a| !a.starts_with('-')) {
        let lower = file.to_ascii_lowercase();
        match PACKED.iter().find(|(end, _)| lower.ends_with(end)) {
            Some((end, to))
                if file.len() > end.len() && file.is_char_boundary(file.len() - end.len()) =>
            {
                out.files
                    .push(format!("{}{to}", &file[..file.len() - end.len()]))
            }
            _ => out.dirs.push(HERE.to_string()),
        }
    }
}

fn patch(args: &[String], out: &mut Targets) {
    let named = option_values(args, &['o'], &["--output"]);
    if !named.is_empty() {
        out.files.extend(named);
        return;
    }
    out.dirs.push(
        option_values(args, &['d'], &["--directory"])
            .pop()
            .unwrap_or_else(|| HERE.to_string()),
    );
}

fn targets_of(name: &str, args: &[String]) -> Targets {
    let mut out = Targets::default();
    if extracts(name, args) {
        out.dirs.extend(write_targets(name, args));
    } else if !matches!(name, "curl" | "wget") {
        out.files.extend(write_targets(name, args));
    }
    if TOUCHES.contains(&name) {
        out.files
            .extend(args.iter().filter(|a| !a.starts_with('-')).cloned());
    }
    if name == "sed"
        && args
            .iter()
            .any(|a| a.starts_with("-i") || a == "--in-place")
    {
        out.files
            .extend(args.iter().filter(|a| !a.starts_with('-')).skip(1).cloned());
    }
    match name {
        n if COPIES.contains(&n) => copies(n, args, &mut out),
        "curl" => curl(args, &mut out),
        "wget" => wget(args, &mut out),
        "gh" => {
            gh(args, &mut out);
            out.files.extend(clone_dir(name, args));
        }
        "git" => {
            git(args, &mut out);
            out.files.extend(clone_dir(name, args));
        }
        "patch" => patch(args, &mut out),
        n => unpacked(n, args, &mut out),
    }
    out
}

fn clone_dir(name: &str, args: &[String]) -> Vec<String> {
    let Some(at) = args.iter().position(|a| a == "clone") else {
        return Vec::new();
    };
    if name == "gh" && args.iter().take(at).all(|a| a != "repo") {
        return Vec::new();
    }
    let mut rest = Vec::new();
    let mut i = at + 1;
    while let Some(arg) = args.get(i) {
        if arg == "--" {
            break;
        }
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

pub(crate) fn writes_in(
    part: &str,
    cmd: &Command,
    dir: Option<&Path>,
    folder: Option<&Path>,
) -> Vec<String> {
    let home = folder.map(|f| f.to_string_lossy().to_lowercase());
    let mut targets = Targets {
        files: redirects(part),
        dirs: Vec::new(),
    };
    if let Some((head, args)) = cmd.words.split_first() {
        let found = targets_of(&name_of(head), args);
        targets.files.extend(found.files);
        targets.dirs.extend(found.dirs);
    }
    let mut out = Vec::new();
    for target in targets.files.iter().filter(|t| !unresolved(t)) {
        out.extend(
            forms(dir, target)
                .into_iter()
                .filter(|form| not_folder_or_above(form, home.as_deref())),
        );
    }
    for target in &targets.dirs {
        let target = if unresolved(target) {
            HERE
        } else {
            target.as_str()
        };
        out.extend(
            forms(dir, target)
                .into_iter()
                .filter(|form| !matches!(form.trim_end_matches('/'), "" | "." | "..")),
        );
    }
    out
}

pub(crate) fn writes_of(command: &str, folder: Option<&Path>) -> Vec<String> {
    let parsed = split(command);
    let mut walk = Walk::new(folder);
    let mut out = Vec::new();
    for (index, raw) in parsed.commands.iter().enumerate() {
        let cmd = walk.expand(raw);
        let dir = walk.dir();
        let part = parsed.parts.get(index).map(|part| &part[..]).unwrap_or("");
        out.extend(writes_in(part, &cmd, dir.as_deref(), folder));
        if !walk.step(&cmd) {
            break;
        }
    }
    out
}

pub(crate) fn covers(written: &str, file: &str) -> bool {
    written == file
        || file
            .strip_prefix(written.trim_end_matches('/'))
            .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
#[path = "shell_writes_tests.rs"]
mod tests;
