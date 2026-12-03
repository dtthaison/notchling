use crate::bots_cli::{Plan, USAGE};
use crate::jobs_cli::Scanned;
use notchling_local_api::ops;
use serde_json::json;

const FILE_MAX: u64 = 64 * 1024;

fn read(path: &str, flag: &str) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|_| format!("{flag} can't read {path}."))?;
    if !meta.is_file() || meta.len() > FILE_MAX {
        return Err(format!("{flag} takes a text file of 64 KB at most."));
    }
    std::fs::read_to_string(path).map_err(|_| format!("{flag} can't read {path} as text."))
}

pub(crate) fn open(scanned: &Scanned) -> Result<Plan, String> {
    let title = scanned
        .one("title")
        .ok_or_else(|| format!("Say the title with --title.\n{USAGE}"))?;
    let body_file = scanned
        .one("body-file")
        .ok_or_else(|| format!("Say the body with --body-file.\n{USAGE}"))?;
    let mut args = json!({"title": title, "body": read(body_file, "--body-file")?});
    if let Some(project) = scanned.one("project") {
        args["project"] = json!(project);
    }
    if scanned.one("small").is_some() {
        args["small"] = json!(true);
    }
    if let Some(repro) = scanned.one("repro") {
        args["repro"] = json!(read(repro, "--repro")?);
    }
    Ok(Plan::Call(ops::BOTS_ISSUE_OPEN, args))
}

#[cfg(test)]
#[path = "bots_cli_issue_tests.rs"]
mod tests;
