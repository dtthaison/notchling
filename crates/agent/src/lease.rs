use notchling_engine::tools::notchling_agent::lease::{self as shared, Holder};
use std::fs::File;
use std::io::{Seek, Write};
use std::path::Path;

pub use shared::lock_path;

pub struct Lease {
    file: File,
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

fn open_lock(path: &Path) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn write_holder(file: &mut File, holder: Holder) -> std::io::Result<()> {
    file.set_len(0)?;
    file.rewind()?;
    file.write_all(shared::render(holder).as_bytes())?;
    file.sync_all()
}

impl Lease {
    pub fn acquire(home: &Path, id: &str) -> Option<Lease> {
        let pid = std::process::id();
        let start = shared::start_of(pid)?;
        Self::acquire_as(home, id, Holder { pid, start })
    }

    pub fn acquire_for<T, E>(
        home: &Path,
        id: &str,
        found: impl FnOnce() -> Result<T, E>,
    ) -> Option<Result<(Lease, T), E>> {
        let lease = Self::acquire(home, id)?;
        Some(found().map(|found| (lease, found)))
    }

    pub(crate) fn acquire_as(home: &Path, id: &str, me: Holder) -> Option<Lease> {
        if !valid(id) {
            return None;
        }
        let path = shared::lock_path(home, id);
        make_run_dir(path.parent()?).ok()?;
        let mut file = open_lock(&path).ok()?;
        if !shared::try_lock(&file) {
            return None;
        }
        write_holder(&mut file, me).ok()?;
        Some(Lease { file })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.file.set_len(0);
        shared::unlock(&self.file);
    }
}

#[cfg(test)]
#[path = "lease_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "lease_issue_460_tests.rs"]
mod issue_460_tests;
