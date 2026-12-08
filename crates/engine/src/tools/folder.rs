use std::io::ErrorKind;
use std::path::Path;

pub fn gone(folder: &str) -> Option<String> {
    if folder.is_empty() {
        return None;
    }
    match std::fs::metadata(Path::new(folder)) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            Some(notchling_locale::chat::folder_gone(folder))
        }
        _ => None,
    }
}
