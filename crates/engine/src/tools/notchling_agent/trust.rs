use serde::Deserialize;
use std::io::ErrorKind;
use std::path::Path;

pub const FILE: &str = "trusted-folders.json";

#[derive(Default, Deserialize)]
#[serde(default)]
struct Doc {
    folders: Vec<String>,
}

pub fn canonical(folder: &Path) -> String {
    folder
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf())
        .display()
        .to_string()
}

pub fn read(home: &Path) -> Result<Option<Vec<String>>, String> {
    let path = home.join(FILE);
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() => Err(format!("{} isn't a regular file.", path.display())),
        Ok(_) => {
            let bytes = std::fs::read(&path)
                .map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
            serde_json::from_slice::<Doc>(&bytes)
                .map(|doc| Some(doc.folders))
                .map_err(|_| format!("{} isn't valid.", path.display()))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Couldn't read {}: {e}", path.display())),
    }
}

pub fn listed(home: &Path, folder: &Path) -> bool {
    let want = canonical(folder);
    read(home)
        .ok()
        .flatten()
        .is_some_and(|folders| folders.contains(&want))
}
