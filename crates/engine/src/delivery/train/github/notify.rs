use super::super::host::HostError;
use super::super::types::Eject;
use super::{sha_ok, Api};
use serde_json::json;

pub const LABEL: &str = "notchling:ejected";
pub const STATUS: &str = "delivery-train";
const REASON_MAX: usize = 500;
const DESCRIPTION_MAX: usize = 140;

fn clean(text: &str, max: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(max).collect()
}

pub(super) fn eject(api: &Api<'_>, eject: &Eject) -> Result<(), HostError> {
    sha_ok(&eject.head)?;
    if eject.number == 0 {
        return Err(HostError::Refused("a pull request number is not 0".into()));
    }
    let reason = clean(&eject.reason, REASON_MAX);
    let n = eject.number;
    let comment = json!({
        "body": format!("The merge train took this pull request out of its batch: {reason}.\n\nIt goes back to its lane. Push a fix and it joins the next batch."),
    });
    let label = json!({"labels": [LABEL]});
    let status = json!({
        "state": "failure",
        "context": STATUS,
        "description": clean(&reason, DESCRIPTION_MAX),
    });
    let results = [
        api.call("POST", &format!("/issues/{n}/comments"), Some(&comment)),
        api.call("POST", &format!("/issues/{n}/labels"), Some(&label)),
        api.call("POST", &format!("/statuses/{}", eject.head), Some(&status)),
    ];
    match results.into_iter().find_map(Result::err) {
        Some(error) => Err(error.into()),
        None => Ok(()),
    }
}
