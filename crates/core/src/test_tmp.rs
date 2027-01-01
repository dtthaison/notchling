pub use notchling_platform::files::short_temp;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Once};

static PATHS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static HOOK: Once = Once::new();

extern "C" fn sweep_all() {
    let paths = match PATHS.lock() {
        Ok(mut paths) => std::mem::take(&mut *paths),
        Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
    };
    for path in paths {
        remove(&path);
    }
}

fn remove(path: &Path) {
    if std::fs::remove_dir_all(path).is_err() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
        }
        if std::fs::remove_dir_all(path).is_err() {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub fn sweep_at_exit(path: PathBuf) -> PathBuf {
    HOOK.call_once(|| {
        unsafe { libc::atexit(sweep_all) };
    });
    if let Ok(mut paths) = PATHS.lock() {
        paths.push(path.clone());
    }
    path
}
