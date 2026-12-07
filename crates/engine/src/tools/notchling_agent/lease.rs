use std::io::Read;
use std::path::{Path, PathBuf};

pub const RECENT_MS: i64 = 120_000;
pub const MAX_LOCK_BYTES: u64 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Holder {
    pub pid: u32,
    pub start: u64,
}

pub fn lock_path(home: &Path, id: &str) -> PathBuf {
    home.join("run").join(format!("{id}.lock"))
}

pub const NEST_ROOM: usize = 16;

#[cfg(unix)]
pub fn sock_max() -> usize {
    let whole = std::mem::size_of::<libc::sockaddr_un>();
    whole - std::mem::offset_of!(libc::sockaddr_un, sun_path) - 1
}

#[cfg(not(unix))]
pub fn sock_max() -> usize {
    103
}

fn sock_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn fnv(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

pub fn sock_path(home: &Path, id: &str) -> Option<PathBuf> {
    if !sock_id(id) {
        return None;
    }
    let run = home.join("run");
    let max = sock_max();
    if run.as_os_str().len() + NEST_ROOM > max {
        return None;
    }
    let full = run.join(format!("{id}.sock"));
    if full.as_os_str().len() <= max {
        return Some(full);
    }
    let short = run.join(format!("h{:016x}.sock", fnv(id)));
    (short.as_os_str().len() <= max).then_some(short)
}

pub fn claim(home: &Path, id: &str) -> Option<std::fs::File> {
    let path = lock_path(home, id);
    let mut dir = std::fs::DirBuilder::new();
    let mut options = std::fs::File::options();
    dir.recursive(true);
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        dir.mode(0o700);
        options.mode(0o600);
    }
    dir.create(path.parent()?).ok()?;
    let file = options.open(&path).ok()?;
    file.try_lock().ok()?;
    Some(file)
}

pub fn start_of(pid: u32) -> Option<u64> {
    crate::tools::codex::process::start_of(pid)
}

pub fn render(holder: Holder) -> String {
    format!("{} {}\n", holder.pid, holder.start)
}

pub fn parse(text: &str) -> Option<Holder> {
    let body = text.strip_suffix('\n')?;
    let (pid, start) = body.split_once(' ')?;
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if !digits(pid) || !digits(start) {
        return None;
    }
    let pid: u32 = pid.parse().ok()?;
    let start: u64 = start.parse().ok()?;
    (pid > 1).then_some(Holder { pid, start })
}

pub fn read_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_LOCK_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_LOCK_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

pub fn read_holder(path: &Path) -> Option<Holder> {
    parse(&read_text(path)?)
}

pub fn id_held_by(home: &Path, holder: Holder) -> Option<String> {
    let entries = std::fs::read_dir(home.join("run")).ok()?;
    let mut found = entries.flatten().filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let id = name.strip_suffix(".lock")?.to_owned();
        (read_holder(&entry.path()) == Some(holder)).then_some(id)
    });
    let only = found.next()?;
    found.next().is_none().then_some(only)
}

pub fn held_by_lock(home: &Path, id: &str, is_alive: &dyn Fn(u32) -> bool) -> bool {
    match read_holder(&lock_path(home, id)) {
        Some(holder) => {
            is_alive(holder.pid) && start_of(holder.pid).is_none_or(|start| start == holder.start)
        }
        None => false,
    }
}

pub fn held(
    home: &Path,
    id: &str,
    wrote_ms: i64,
    now_ms: i64,
    is_alive: &dyn Fn(u32) -> bool,
) -> bool {
    match read_holder(&lock_path(home, id)) {
        Some(holder) => {
            is_alive(holder.pid) && start_of(holder.pid).is_none_or(|start| start == holder.start)
        }
        None => (0..RECENT_MS).contains(&now_ms.saturating_sub(wrote_ms)),
    }
}
