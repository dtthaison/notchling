use std::io::Write;
use std::path::{Path, PathBuf};

pub struct Lease {
    path: PathBuf,
    pid: u32,
}

pub fn lock_path(home: &Path, id: &str) -> PathBuf {
    home.join("run").join(format!("{id}.lock"))
}

fn valid(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn pid_in(path: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(path).ok()?;
    text.split(|c: char| !c.is_ascii_digit())
        .find(|part| !part.is_empty())
        .and_then(|part| part.parse().ok())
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

fn create_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

impl Lease {
    pub fn acquire(home: &Path, id: &str) -> Option<Lease> {
        Self::acquire_as(
            home,
            id,
            std::process::id(),
            &notchling_engine::delegate::record::pid_alive,
        )
    }

    pub(crate) fn acquire_as(
        home: &Path,
        id: &str,
        pid: u32,
        is_alive: &dyn Fn(u32) -> bool,
    ) -> Option<Lease> {
        if !valid(id) {
            return None;
        }
        let path = lock_path(home, id);
        make_run_dir(path.parent()?).ok()?;
        for _ in 0..2 {
            match create_file(&path) {
                Ok(mut file) => {
                    writeln!(file, "{pid}").ok()?;
                    return Some(Lease { path, pid });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if let Some(other) = pid_in(&path) {
                        if other != pid && is_alive(other) {
                            return None;
                        }
                    }
                    std::fs::remove_file(&path).ok()?;
                }
                Err(_) => return None,
            }
        }
        None
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if pid_in(&self.path) == Some(self.pid) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
#[path = "lease_tests.rs"]
mod tests;
