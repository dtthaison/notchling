use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone)]
pub struct Pids(Arc<dyn Fn() -> Vec<u32> + Send + Sync>);

impl std::fmt::Debug for Pids {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pids")
    }
}

impl Pids {
    pub fn of(list: impl Fn() -> Vec<u32> + Send + Sync + 'static) -> Pids {
        Pids(Arc::new(list))
    }

    pub fn list(&self) -> Vec<u32> {
        (self.0)()
    }

    pub fn everyone() -> Pids {
        #[cfg(unix)]
        return Pids::of(super::procs::all_pids);
        #[cfg(not(unix))]
        Pids::of(Vec::new)
    }

    pub fn started_here(files: Vec<PathBuf>) -> Pids {
        #[cfg(unix)]
        return Pids::of(move || {
            let mut own = super::procs::below(std::process::id());
            let noted = files.iter().filter_map(|file| {
                std::fs::read_to_string(file)
                    .ok()?
                    .trim()
                    .parse::<u32>()
                    .ok()
            });
            own.extend(noted);
            own
        });
        #[cfg(not(unix))]
        Pids::of(move || {
            let _ = &files;
            Vec::new()
        })
    }
}

impl Pids {
    pub fn in_folder(&self, folder: &Path) -> bool {
        #[cfg(unix)]
        {
            let all = self.list();
            let inside = |pid: &u32| {
                let places = super::procs::places_of(*pid);
                places.iter().any(|place| place.starts_with(folder))
            };
            all.is_empty() || all.iter().any(inside)
        }
        #[cfg(not(unix))]
        {
            let _ = folder;
            true
        }
    }
}

impl Default for Pids {
    fn default() -> Pids {
        Pids::started_here(Vec::new())
    }
}

#[cfg(test)]
#[path = "pids_tests.rs"]
mod tests;
