use crate::contract::caller::is_safe_id;
use std::path::{Component, Path, PathBuf};

pub const VARIABLE: &str = crate::contract::caller::NOTCHLING;
pub const CLI: &str = "agy";

pub fn is_cli_name(name: Option<&str>) -> bool {
    name == Some(CLI)
}

pub fn session_in(root: &Path, file: &Path) -> Option<String> {
    let mut parts = file.strip_prefix(root).ok()?.components();
    let mut next = || match parts.next() {
        Some(Component::Normal(part)) => part.to_str(),
        _ => None,
    };
    let id = match next()? {
        "brain" => next()?,
        "conversations" => next()?.split('.').next()?,
        _ => return None,
    };
    (!id.is_empty()).then(|| id.to_string())
}

pub fn single_session_in(root: &Path, files: &[PathBuf]) -> Option<String> {
    let mut only: Option<String> = None;
    for file in files {
        let Some(id) = session_in(root, file) else {
            continue;
        };
        match &only {
            None => only = Some(id),
            Some(seen) if seen == &id => {}
            Some(_) => return None,
        }
    }
    only
}

pub fn session_exists(root: &Path, id: &str) -> bool {
    is_safe_id(id)
        && (root
            .join("conversations")
            .join(format!("{id}.pb"))
            .is_file()
            || root
                .join("conversations")
                .join(format!("{id}.db"))
                .is_file()
            || root.join("brain").join(id).is_dir())
}
