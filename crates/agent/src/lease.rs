use notchling_engine::tools::notchling_agent::lease::{self as shared, Holder};
use std::io::Write;
use std::path::{Path, PathBuf};

pub use shared::lock_path;

pub struct Lease {
    path: PathBuf,
    text: String,
}

fn valid(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn make_run_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

fn write_temp(path: &Path, text: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

fn nonce() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

fn live(holder: Holder) -> bool {
    notchling_engine::delegate::record::pid_alive(holder.pid)
        && shared::start_of(holder.pid).is_none_or(|start| start == holder.start)
}

fn claim(
    temp: &Path,
    path: &Path,
    dir: &Path,
    id: &str,
    now: u128,
    alive: &dyn Fn(Holder) -> bool,
) -> bool {
    for round in 0..3 {
        match std::fs::hard_link(temp, path) {
            Ok(()) => return true,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return false,
        }
        let seen = shared::read_text(path);
        if seen.as_deref().and_then(shared::parse).is_some_and(alive) {
            return false;
        }
        let grave = dir.join(format!(".{id}.{now}.{round}.stale"));
        if std::fs::rename(path, &grave).is_err() {
            continue;
        }
        if shared::read_text(&grave) == seen {
            let _ = std::fs::remove_file(&grave);
            continue;
        }
        let _ = std::fs::hard_link(&grave, path);
        let _ = std::fs::remove_file(&grave);
        return false;
    }
    false
}

impl Lease {
    pub fn acquire(home: &Path, id: &str) -> Option<Lease> {
        let pid = std::process::id();
        let start = shared::start_of(pid)?;
        Self::acquire_as(home, id, Holder { pid, start }, &live)
    }

    pub(crate) fn acquire_as(
        home: &Path,
        id: &str,
        me: Holder,
        alive: &dyn Fn(Holder) -> bool,
    ) -> Option<Lease> {
        if !valid(id) {
            return None;
        }
        let path = shared::lock_path(home, id);
        let dir = path.parent()?;
        make_run_dir(dir).ok()?;
        let now = nonce();
        let text = shared::render(me);
        let temp = dir.join(format!(".{id}.{}.{now}.tmp", me.pid));
        write_temp(&temp, &text).ok()?;
        let won = claim(&temp, &path, dir, id, now, alive);
        let _ = std::fs::remove_file(&temp);
        won.then_some(Lease { path, text })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if shared::read_text(&self.path).as_deref() == Some(self.text.as_str()) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
#[path = "lease_tests.rs"]
mod tests;
