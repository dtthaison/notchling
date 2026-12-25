use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub const MAX_BYTES: usize = 50 * 1024;
pub const MAX_LINES: usize = 2000;
const SPILLED_TO: &str = "The full output is in ";
const SPILLED_END: &str = "; search it with Grep";

#[derive(Debug, PartialEq, Eq)]
pub struct Capped {
    pub text: String,
    pub spill: Option<PathBuf>,
}

fn cut_at(text: &str, mut at: usize) -> usize {
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn safe_name(call: &str) -> String {
    let name: String = call
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    if name.is_empty() {
        "call".to_string()
    } else {
        name
    }
}

pub(crate) fn spilled(text: &str) -> impl Iterator<Item = &str> {
    text.split(SPILLED_TO)
        .skip(1)
        .filter_map(|rest| rest.split_once(SPILLED_END))
        .map(|(path, _)| path)
}

pub fn fits(text: &str) -> bool {
    text.len() <= MAX_BYTES && text.lines().count() <= MAX_LINES
}

pub fn cap(text: &str, call: &str, dir: &Path) -> Option<Capped> {
    if fits(text) {
        return None;
    }
    let spill = save(text, call, dir);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut head = String::new();
    let mut head_lines = 0;
    for line in &lines {
        if head.len() + line.len() > MAX_BYTES * 3 / 5 || head_lines >= MAX_LINES * 3 / 5 {
            break;
        }
        head.push_str(line);
        head_lines += 1;
    }
    if head.is_empty() {
        head = text[..cut_at(text, MAX_BYTES * 3 / 5)].to_string();
    }
    let mut tail_parts: Vec<&str> = Vec::new();
    let mut tail_len = 0;
    for line in lines
        .iter()
        .rev()
        .take(lines.len().saturating_sub(head_lines))
    {
        if tail_len + line.len() > MAX_BYTES * 2 / 5 || tail_parts.len() >= MAX_LINES * 2 / 5 {
            break;
        }
        tail_len += line.len();
        tail_parts.push(line);
    }
    tail_parts.reverse();
    let mut tail: String = tail_parts.concat();
    if tail.is_empty() && lines.len() <= head_lines + 1 {
        let from = text.len().saturating_sub(MAX_BYTES * 2 / 5);
        let from = (from..=text.len())
            .find(|i| text.is_char_boundary(*i))
            .unwrap_or(text.len());
        tail = text[from..].to_string();
    }
    let omitted = text.len().saturating_sub(head.len() + tail.len());
    let note = match &spill {
        Some(path) => format!(
            "\n[... {omitted} bytes cut here. {SPILLED_TO}{}{SPILLED_END}, or Read it with an offset ...]\n",
            path.display()
        ),
        None => format!("\n[... {omitted} bytes cut here; the full output couldn't be saved ...]\n"),
    };
    Some(Capped {
        text: format!("{head}{note}{tail}"),
        spill,
    })
}

#[cfg(unix)]
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(text.as_bytes())
}

#[cfg(not(unix))]
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?
        .write_all(text.as_bytes())
}

#[cfg(unix)]
fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

pub(crate) fn save(text: &str, call: &str, dir: &Path) -> Option<PathBuf> {
    make_private_dir(dir).ok()?;
    let path = dir.join(format!("{}.txt", safe_name(call)));
    match write_private(&path, text) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            if !path.symlink_metadata().ok()?.is_file() {
                return None;
            }
            let mut existing = Vec::new();
            std::fs::File::open(&path)
                .ok()?
                .take(text.len() as u64 + 1)
                .read_to_end(&mut existing)
                .ok()?;
            if existing != text.as_bytes() {
                return None;
            }
        }
        Err(_) => return None,
    }
    Some(path)
}
