use super::ToolContext;
use ignore::WalkBuilder;
use std::path::{Path, PathBuf};

pub const MAX_RESULTS: usize = 100;

pub fn files(root: &Path, ctx: &ToolContext) -> Vec<PathBuf> {
    let denied = ctx.file_policy.clone();
    let hidden = ctx.hidden.clone();
    let sensitive = ctx.mode != crate::permission::Mode::Full
        && !ctx
            .file_access
            .as_ref()
            .is_some_and(|access| access.sensitive);
    let mut out = Vec::new();
    let walker = WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .follow_links(false)
        .filter_entry(move |e| {
            e.file_name() != ".git"
                && !denied.denied(e.path())
                && (!sensitive || !crate::sandbox_paths::sensitive(e.path()))
        })
        .build();
    for entry in walker.filter_map(Result::ok) {
        if entry.file_type().is_some_and(|t| t.is_file()) && !hidden.unreadable(entry.path()) {
            out.push(entry.into_path());
        }
    }
    out.sort();
    out
}

pub fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}
