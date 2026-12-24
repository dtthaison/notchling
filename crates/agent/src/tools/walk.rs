use super::ToolContext;
use ignore::WalkBuilder;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const MAX_RESULTS: usize = 100;

#[derive(Default)]
pub struct LeftOut(BTreeSet<String>);

impl LeftOut {
    pub fn said(&self, mut answer: String) -> String {
        if !self.0.is_empty() {
            let rules: Vec<&str> = self.0.iter().map(String::as_str).collect();
            answer.push_str(&format!(
                "\n[Some paths are left out because of a deny rule: {}. They aren't searched or shown, so a file missing here may still exist.]",
                rules.join(", ")
            ));
        }
        answer
    }
}

pub fn files(root: &Path, ctx: &ToolContext) -> (Vec<PathBuf>, LeftOut) {
    let denied = ctx.file_policy.clone();
    let hidden = ctx.hidden.clone();
    let sensitive = ctx.mode != crate::permission::Mode::Full
        && !ctx
            .file_access
            .as_ref()
            .is_some_and(|access| access.sensitive);
    let mut out = Vec::new();
    let mut left_out = LeftOut::default();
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
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        match hidden.hiding(entry.path()) {
            Some(rule) => {
                left_out.0.insert(rule.to_string());
            }
            None => out.push(entry.into_path()),
        }
    }
    out.sort();
    (out, left_out)
}

pub fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}
