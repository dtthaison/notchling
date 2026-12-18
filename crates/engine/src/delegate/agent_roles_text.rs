use std::fs::{File, OpenOptions};
use std::path::Path;
use std::time::{Duration, Instant};

const LOCK_WAIT: Duration = Duration::from_secs(5);
const LOCK_TICK: Duration = Duration::from_millis(20);

pub struct Lock {
    _file: File,
}

pub fn lock(target: &Path) -> Result<Lock, String> {
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let path = target.with_file_name(format!(".{name}.lock"));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let file = options.open(&path).map_err(|e| e.to_string())?;
    let until = Instant::now() + LOCK_WAIT;
    loop {
        if try_lock(&file) {
            return Ok(Lock { _file: file });
        }
        if Instant::now() >= until {
            return Err(format!("{} is busy", target.display()));
        }
        std::thread::sleep(LOCK_TICK);
    }
}

#[cfg(unix)]
fn try_lock(file: &File) -> bool {
    use std::os::unix::io::AsRawFd;
    unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
}

#[cfg(not(unix))]
fn try_lock(_file: &File) -> bool {
    true
}

struct Member {
    key: String,
    start: usize,
    end: usize,
}

fn skip_space(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && bytes[at].is_ascii_whitespace() {
        at += 1;
    }
    at
}

fn string_end(bytes: &[u8], open: usize) -> Option<usize> {
    let mut at = open + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'"' => return Some(at + 1),
            _ => at += 1,
        }
    }
    None
}

fn value_end(bytes: &[u8], start: usize) -> Option<usize> {
    match bytes.get(start)? {
        b'"' => string_end(bytes, start),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut at = start;
            while at < bytes.len() {
                match bytes[at] {
                    b'"' => {
                        at = string_end(bytes, at)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(at + 1);
                        }
                    }
                    _ => {}
                }
                at += 1;
            }
            None
        }
        _ => {
            let mut at = start;
            while at < bytes.len() && !matches!(bytes[at], b',' | b'}' | b']') {
                at += 1;
            }
            let trimmed = std::str::from_utf8(&bytes[start..at])
                .ok()?
                .trim_end()
                .len();
            Some(start + trimmed)
        }
    }
}

fn members(text: &str, open: usize) -> Option<(Vec<Member>, usize)> {
    let bytes = text.as_bytes();
    let mut list = Vec::new();
    let mut at = skip_space(bytes, open + 1);
    if bytes.get(at) == Some(&b'}') {
        return Some((list, at));
    }
    loop {
        if bytes.get(at) != Some(&b'"') {
            return None;
        }
        let key_end = string_end(bytes, at)?;
        let key: String = serde_json::from_str(&text[at..key_end]).ok()?;
        at = skip_space(bytes, key_end);
        if bytes.get(at) != Some(&b':') {
            return None;
        }
        let start = skip_space(bytes, at + 1);
        let end = value_end(bytes, start)?;
        list.push(Member { key, start, end });
        at = skip_space(bytes, end);
        match bytes.get(at) {
            Some(b',') => at = skip_space(bytes, at + 1),
            Some(b'}') => return Some((list, at)),
            _ => return None,
        }
    }
}

fn insert(text: &str, members: &[Member], close: usize, entry: &str) -> String {
    let (before, after) = text.split_at(close);
    match members.last() {
        Some(last) => format!("{},{entry}{}", &text[..last.end], &text[last.end..]),
        None => format!("{}{entry}{after}", before.trim_end()),
    }
}

pub fn with_roles(text: &str, section: &str, roles: &str) -> Option<String> {
    if text.trim().is_empty() {
        let fresh = format!("{{\n  \"{section}\": {{\"roles\": {roles}}}\n}}\n");
        return Some(fresh);
    }
    let open = skip_space(text.as_bytes(), 0);
    if text.as_bytes().get(open) != Some(&b'{') {
        return None;
    }
    let (root, root_close) = members(text, open)?;
    let edited = match root.iter().find(|m| m.key == section) {
        Some(agent) => {
            if text.as_bytes().get(agent.start) != Some(&b'{') {
                return None;
            }
            let (inner, inner_close) = members(text, agent.start)?;
            match inner.iter().find(|m| m.key == "roles") {
                Some(old) => format!("{}{roles}{}", &text[..old.start], &text[old.end..]),
                None => insert(text, &inner, inner_close, &format!("\"roles\": {roles}")),
            }
        }
        None => insert(
            text,
            &root,
            root_close,
            &format!("\n  \"{section}\": {{\"roles\": {roles}}}\n"),
        ),
    };
    serde_json::from_str::<serde_json::Value>(&edited)
        .ok()
        .filter(serde_json::Value::is_object)
        .map(|_| edited)
}

#[cfg(test)]
#[path = "agent_roles_text_tests.rs"]
mod tests;
