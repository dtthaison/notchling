use super::verdict_state::VerdictRow;
use super::verify::Outcome;
use notchling_engine::forge::{CheckRun, Conclusion};

const WORDS: &str = include_str!("../../../../locales/en/mac/github-comments.ftl");

fn word(key: &str) -> &'static str {
    WORDS
        .lines()
        .filter_map(|line| line.split_once(" = "))
        .find_map(|(name, text)| {
            (name.strip_prefix("github-comments-") == Some(key)).then_some(text)
        })
        .unwrap_or_default()
}

pub fn issue_link(repo: &str, number: u64) -> String {
    notchling_engine::forge::links::issue_page(repo, number)
}

pub fn reproduced(rows: &[VerdictRow]) -> bool {
    !rows.is_empty()
        && rows
            .iter()
            .all(|row| row.outcome == Outcome::Reproduced.as_str())
}

fn details_url(row: &VerdictRow) -> String {
    row.posting
        .comment_url
        .clone()
        .filter(|url| url.starts_with("https://"))
        .unwrap_or_else(|| issue_link(&row.repo, row.number))
}

pub fn no_bug_check(check: &str, head_sha: &str, linked: bool, run: &str) -> CheckRun {
    let key = if linked { "repro-no-bug" } else { "repro-none" };
    let title = word(key).to_string();
    CheckRun {
        name: check.to_string(),
        head_sha: head_sha.to_string(),
        conclusion: Conclusion::Success,
        summary: format!("{title}\n{}", word("repro-run").replace("{ $run }", run)),
        title,
        details_url: String::new(),
    }
}

pub fn repro_check(check: &str, head_sha: &str, rows: &[VerdictRow], run: &str) -> CheckRun {
    let passed = reproduced(rows);
    let mut lines: Vec<String> = rows
        .iter()
        .map(|row| {
            word("repro-item")
                .replace("{ $number }", &row.number.to_string())
                .replace("{ $outcome }", &row.outcome.replace('_', " "))
        })
        .collect();
    lines.push(word("repro-run").replace("{ $run }", run));
    CheckRun {
        name: check.to_string(),
        head_sha: head_sha.to_string(),
        conclusion: if passed {
            Conclusion::Success
        } else {
            Conclusion::Failure
        },
        title: word(if passed { "repro-pass" } else { "repro-fail" }).to_string(),
        summary: lines.join("\n"),
        details_url: rows
            .iter()
            .find(|row| row.outcome != Outcome::Reproduced.as_str())
            .or(rows.first())
            .map(details_url)
            .unwrap_or_default(),
    }
}

pub fn no_test_check(check: &str, head_sha: &str, rows: &[VerdictRow], run: &str) -> CheckRun {
    let title = word("repro-no-test").to_string();
    CheckRun {
        conclusion: Conclusion::Failure,
        summary: format!("{title}\n{}", word("repro-run").replace("{ $run }", run)),
        title,
        ..repro_check(check, head_sha, rows, run)
    }
}

pub fn cut_check(check: &str, head_sha: &str, rows: &[VerdictRow], run: &str) -> CheckRun {
    let title = word("repro-cut").to_string();
    CheckRun {
        conclusion: Conclusion::Failure,
        summary: format!("{title}\n{}", word("repro-run").replace("{ $run }", run)),
        title,
        ..repro_check(check, head_sha, rows, run)
    }
}

pub fn no_verdict_check(
    check: &str,
    head_sha: &str,
    repo: &str,
    numbers: &[u64],
    run: &str,
) -> CheckRun {
    let title = word("repro-no-verdict").to_string();
    let mut lines: Vec<String> = numbers
        .iter()
        .map(|number| {
            word("repro-item")
                .replace("{ $number }", &number.to_string())
                .replace("{ $outcome }", word("repro-unjudged"))
        })
        .collect();
    lines.push(word("repro-run").replace("{ $run }", run));
    CheckRun {
        name: check.to_string(),
        head_sha: head_sha.to_string(),
        conclusion: Conclusion::Failure,
        summary: lines.join("\n"),
        title,
        details_url: numbers
            .first()
            .map(|number| issue_link(repo, *number))
            .unwrap_or_default(),
    }
}

pub fn missing_check(check: &str, head_sha: &str, numbers: &[u64], run: &str) -> CheckRun {
    let title = word("repro-missing").to_string();
    let mut lines: Vec<String> = numbers
        .iter()
        .map(|number| {
            word("repro-item")
                .replace("{ $number }", &number.to_string())
                .replace("{ $outcome }", word("repro-unfound"))
        })
        .collect();
    lines.push(word("repro-run").replace("{ $run }", run));
    CheckRun {
        name: check.to_string(),
        head_sha: head_sha.to_string(),
        conclusion: Conclusion::Failure,
        summary: lines.join("\n"),
        title,
        details_url: String::new(),
    }
}

pub fn too_many_check(check: &str, head_sha: &str, run: &str) -> CheckRun {
    let title = word("repro-too-many").to_string();
    CheckRun {
        name: check.to_string(),
        head_sha: head_sha.to_string(),
        conclusion: Conclusion::Neutral,
        summary: format!("{title}\n{}", word("repro-run").replace("{ $run }", run)),
        title,
        details_url: String::new(),
    }
}
