use std::path::{Path, PathBuf};
use std::sync::{Mutex, Once};

static PATHS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
#[cfg_attr(not(unix), allow(dead_code))]
static HOOK: Once = Once::new();

#[cfg_attr(not(unix), allow(dead_code))]
extern "C" fn sweep_all() {
    let paths = match PATHS.lock() {
        Ok(mut paths) => std::mem::take(&mut *paths),
        Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
    };
    for path in paths {
        remove(&path);
    }
}

#[cfg_attr(not(unix), allow(dead_code))]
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
    #[cfg(unix)]
    HOOK.call_once(|| {
        unsafe { libc::atexit(sweep_all) };
    });
    if let Ok(mut paths) = PATHS.lock() {
        paths.push(path.clone());
    }
    path
}
