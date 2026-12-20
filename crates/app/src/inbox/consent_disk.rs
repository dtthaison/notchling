use notchling_locale as t;
use serde_json::Value;

use super::consent_card::text;

pub(super) fn disk_line(line: &str, args: &Value) -> Option<String> {
    Some(match line {
        "disk-clean-line" => {
            let branch = text(args, "branch").unwrap_or_default();
            let why = match text(args, "why")? {
                "gone" => t::disk::clean_why_gone().to_owned(),
                "merged" => t::disk::clean_why_merged(branch),
                _ => return None,
            };
            t::disk::clean_line(text(args, "size")?, text(args, "folder")?, &why)
        }
        _ => return None,
    })
}

#[cfg(test)]
#[path = "consent_disk_tests.rs"]
mod tests;
