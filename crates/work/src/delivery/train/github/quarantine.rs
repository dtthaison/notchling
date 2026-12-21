use super::super::host::HostError;
use super::super::quarantine::{add, describe, parse, render, New, Refusal};
use super::super::types::Flaky;
use super::Api;
use crate::delivery::config::Config;
use crate::delivery::pull::{self, Failure, Rest, Target};
use crate::github::Error;
use serde_json::{json, Value};

pub const BRANCH_PREFIX: &str = "agent/delivery-quarantine-";
const PENDING_PAGES: u32 = 3;
const TITLE_TESTS: usize = 3;
const NAME_MAX: usize = 80;

struct Raw<'a, 'b>(&'a Api<'b>);

impl Rest for Raw<'_, '_> {
    fn request(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, Error> {
        self.0.app.request(&self.0.token, method, path, body)
    }
}

fn refused(refusal: &Refusal) -> HostError {
    HostError::Refused(describe(refusal))
}

fn failed(failure: Failure) -> HostError {
    match failure {
        Failure::Github(reason) => HostError::Unavailable(format!(
            "GitHub did not take the quarantine pull request ({reason})"
        )),
        Failure::Exists(branch) => {
            HostError::Unavailable(format!("{branch} is already proposed on GitHub"))
        }
        Failure::Unchanged => HostError::Refused("the quarantine file already says this".into()),
    }
}

fn pending(api: &Api<'_>) -> Result<Option<u64>, HostError> {
    let rows = api.pages("/pulls?state=open", None, PENDING_PAGES)?;
    let ours = api.repo().full();
    Ok(rows.iter().find_map(|row| {
        let head = &row["head"];
        let branch = head["ref"].as_str()?;
        let same = head["repo"]["full_name"].as_str() == Some(ours.as_str());
        let number = row["number"].as_u64().filter(|n| *n > 0)?;
        (same && branch.starts_with(BRANCH_PREFIX)).then_some(number)
    }))
}

fn plain(text: &str, max: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(max).collect()
}

fn open_issue(api: &Api<'_>, flaky: &Flaky, days: u32) -> Result<u64, HostError> {
    let mut body = format!(
        "The merge train saw `{}` fail and then pass on a re-run of `{}`, so it is flaky.\n\n",
        plain(&flaky.test, NAME_MAX),
        plain(&flaky.check, NAME_MAX)
    );
    for url in &flaky.evidence {
        body.push_str(&format!("- {url}\n"));
    }
    body.push_str(&format!(
        "\nA pull request puts it in `.notchling/quarantine.json` for {days} days. Fix the test, then remove it from the file."
    ));
    let made = api.call(
        "POST",
        "/issues",
        Some(&json!({
            "title": format!("Flaky test: {}", plain(&flaky.test, NAME_MAX)),
            "body": body,
        })),
    )?;
    made["number"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(|| HostError::Unavailable("GitHub gave no number for the issue".into()))
}

fn titled(added: &[(String, u64)]) -> String {
    let names: Vec<String> = added
        .iter()
        .take(TITLE_TESTS)
        .map(|(test, _)| plain(test, NAME_MAX))
        .collect();
    let more = added.len().saturating_sub(TITLE_TESTS);
    let tail = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    format!("Quarantine flaky test: {}{tail}", names.join(", "))
}

fn described(added: &[(String, u64)], days: u32) -> String {
    let mut text = String::from("The merge train found these tests flaky:\n\n");
    for (test, issue) in added {
        text.push_str(&format!(
            "- `{}`, part of #{issue}\n",
            plain(test, NAME_MAX)
        ));
    }
    text.push_str(&format!(
        "\nEach is listed in `.notchling/quarantine.json` for {days} days, and the test jobs skip a listed test. Nothing else changes."
    ));
    text
}

pub(super) fn open(
    api: &Api<'_>,
    config: &Config,
    flaky: &[Flaky],
    now: u64,
) -> Result<u64, HostError> {
    if let Some(number) = pending(api)? {
        return Ok(number);
    }
    let rest = Raw(api);
    let path = config.quarantine.file.as_str();
    let (_, text) = pull::current(&rest, api.repo(), path).map_err(failed)?;
    let mut entries = parse(text.as_deref().unwrap_or("")).map_err(|r| refused(&r))?;
    let limits = &config.quarantine;
    let mut added: Vec<(String, u64)> = Vec::new();
    let mut skipped: Option<Refusal> = None;
    for one in flaky {
        let new = |issue: u64| New {
            test: one.test.clone(),
            check: one.check.clone(),
            os: one.os.clone(),
            issue,
            evidence: one.evidence.clone(),
        };
        match add(&entries, new(1), now, limits) {
            Ok(_) => {}
            Err(Refusal::Cap(max)) => return Err(refused(&Refusal::Cap(max))),
            Err(other) => {
                skipped = Some(other);
                continue;
            }
        }
        let issue = open_issue(api, one, limits.days)?;
        entries = add(&entries, new(issue), now, limits).map_err(|r| refused(&r))?;
        added.push((one.test.clone(), issue));
    }
    if added.is_empty() {
        return Err(match skipped {
            Some(refusal) => refused(&refusal),
            None => HostError::Refused("no flaky test to quarantine".into()),
        });
    }
    let title = titled(&added);
    let text = |_: bool| described(&added, limits.days);
    let target = Target {
        path,
        prefix: BRANCH_PREFIX,
        title: &title,
        adopt_title: &title,
        body: &text,
    };
    let opened = pull::open_to(&rest, api.repo(), &target, &render(&entries)).map_err(failed)?;
    Ok(opened.number)
}
