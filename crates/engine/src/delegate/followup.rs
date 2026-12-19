use super::options::{Tool, NO_COMMANDS};
use super::outcome::Outcome;
use super::record::Delegation;

pub const LOG_BYTES: usize = 12 * 1024;

const CONTEXT_LINES: usize = 2;
const TRIMMED_NOTE: &str = "(trimmed log)\n";
const MARKERS: [&str; 7] = [
    "error", "warning:", "failed", "panicked", "fail:", "assert", "-->",
];
const VALUE_FLAGS: [&str; 10] = [
    "--review-rounds",
    "--model",
    "--effort",
    "--folder",
    "--out",
    "--session",
    "--timeout",
    "--prompt-file",
    "--account",
    "--commands",
];

pub fn wants(args: &[String]) -> bool {
    args.first().is_some_and(|a| a == "followup")
}

pub fn find<'a>(records: &'a [Delegation], job: &str) -> Option<&'a Delegation> {
    records
        .iter()
        .filter(|r| r.session.as_deref() == Some(job) || r.id() == job)
        .max_by(|a, b| a.started.total_cmp(&b.started))
}

pub fn line(o: &Outcome) -> Option<String> {
    let session = o.session.as_deref()?;
    let mut line = format!(
        "notchling delegate followup {session} --tool {}",
        o.tool.raw()
    );
    if let Some(account) = &o.account {
        line.push_str(&format!(" --account {account}"));
    }
    line.push_str(" --");
    Some(line)
}

pub fn trim_log(log: &str) -> String {
    let log = log.trim();
    if log.len() <= LOG_BYTES {
        return log.to_string();
    }
    let lines: Vec<&str> = log.lines().collect();
    let hits: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            let lower = l.to_lowercase();
            MARKERS.iter().any(|m| lower.contains(m))
        })
        .map(|(i, _)| i)
        .collect();
    let body = if hits.is_empty() {
        lines.join("\n")
    } else {
        excerpt(&lines, &hits)
    };
    format!(
        "{TRIMMED_NOTE}{}",
        tail(&body, LOG_BYTES - TRIMMED_NOTE.len())
    )
}

fn excerpt(lines: &[&str], hits: &[usize]) -> String {
    let mut keep = vec![false; lines.len()];
    for &hit in hits {
        let from = hit.saturating_sub(CONTEXT_LINES);
        let to = (hit + CONTEXT_LINES).min(lines.len() - 1);
        keep[from..=to].fill(true);
    }
    let mut out: Vec<&str> = Vec::new();
    let mut gap = false;
    for (line, kept) in lines.iter().zip(&keep) {
        if *kept {
            if gap && !out.is_empty() {
                out.push("...");
            }
            gap = false;
            out.push(line);
        } else {
            gap = true;
        }
    }
    out.join("\n")
}

fn tail(body: &str, max: usize) -> &str {
    if body.len() <= max {
        return body;
    }
    let mut start = body.len() - max;
    while !body.is_char_boundary(start) {
        start += 1;
    }
    let rest = &body[start..];
    if body[..start].ends_with('\n') {
        return rest;
    }
    match rest.find('\n') {
        Some(i) if i + 1 < rest.len() => &rest[i + 1..],
        _ => rest,
    }
}

fn value<'a>(args: &'a [String], i: usize, flag: &str) -> Result<&'a str, String> {
    args.get(i + 1)
        .map(String::as_str)
        .filter(|v| !v.starts_with("--"))
        .ok_or_else(|| format!("{flag} needs a value."))
}

pub fn with_log(mut prompt: String, log: &str) -> String {
    let log = trim_log(log);
    if !log.is_empty() {
        prompt.push_str("\n\nLog:\n");
        prompt.push_str(&log);
    }
    prompt
}

pub struct Scan<'a> {
    pub job: &'a str,
    pub file: Option<&'a str>,
    pub tool: Option<&'a str>,
    pub passed: Vec<String>,
    pub text: String,
}

pub fn scan(args: &[String]) -> Result<Scan<'_>, String> {
    let mut job: Option<&str> = None;
    let mut file: Option<&str> = None;
    let mut tool_flag: Option<&str> = None;
    let mut passed: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut i = 1;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--" => {
                text = args[i + 1..].join(" ").trim().to_string();
                break;
            }
            "--file" => {
                file = Some(value(args, i, a)?);
                i += 1;
            }
            "--tool" => {
                tool_flag = Some(value(args, i, a)?);
                i += 1;
            }
            _ if VALUE_FLAGS.contains(&a) => {
                passed.push(a.to_string());
                passed.push(value(args, i, a)?.to_string());
                i += 1;
            }
            "--write" | "--map" | "--json" => passed.push(a.to_string()),
            _ if a.starts_with("--") => return Err(format!("Unknown option {a}.")),
            _ => {
                if job.is_some() {
                    return Err(format!("Unexpected word {a} before --."));
                }
                job = Some(a);
            }
        }
        i += 1;
    }
    let Some(job) = job else {
        return Err("followup needs a job: the session id of the job.".into());
    };
    if text.is_empty() {
        return Err("followup needs the text to send after --.".into());
    }
    Ok(Scan {
        job,
        file,
        tool: tool_flag,
        passed,
        text,
    })
}

pub fn kept_commands(commands: &[String]) -> String {
    if commands.is_empty() {
        NO_COMMANDS.to_string()
    } else {
        commands.join(",")
    }
}

pub fn rewrite(
    args: &[String],
    records: &[Delegation],
    read: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<String>, String> {
    let Scan {
        job,
        file,
        tool: tool_flag,
        passed,
        text,
    } = scan(args)?;
    let has = |flag: &str| passed.iter().any(|p| p == flag);
    let record = find(records, job);
    let mut out: Vec<String> = Vec::new();
    match record {
        Some(record) => {
            let tool = Tool::from_name(&record.tool).ok_or_else(|| {
                format!("Unknown tool {}. Use codex, agy or claude.", record.tool)
            })?;
            let session = record
                .session
                .as_deref()
                .ok_or_else(|| format!("The job {job} has no session yet."))?;
            out.extend([
                tool.raw().to_string(),
                "--session".to_string(),
                session.to_string(),
            ]);
            for (flag, setting) in [
                ("--model", &record.model),
                ("--effort", &record.effort),
                ("--folder", &record.folder),
            ] {
                if let Some(v) = setting.as_ref().filter(|_| !has(flag)) {
                    out.extend([flag.to_string(), v.clone()]);
                }
            }
            if record.write && !has("--write") {
                out.push("--write".into());
            }
            if tool != Tool::Codex && record.write && !has("--commands") {
                out.extend(["--commands".to_string(), kept_commands(&record.commands)]);
            }
            let account = record.account.as_ref().filter(|_| !has("--account"));
            if let (Tool::Claude, Some(account)) = (tool, account) {
                out.extend(["--account".to_string(), account.clone()]);
            }
        }
        None => {
            let Some(name) = tool_flag else {
                return Err(format!(
                    "No delegated job {job} here. Pass --tool <codex|agy|claude> to continue that session anyway."
                ));
            };
            let tool = Tool::from_name(name)
                .ok_or_else(|| format!("Unknown tool {name}. Use codex, agy or claude."))?;
            out.extend([
                tool.raw().to_string(),
                "--session".to_string(),
                job.to_string(),
            ]);
        }
    }
    let mut prompt = text;
    if let Some(path) = file {
        let log = read(path).ok_or_else(|| format!("Couldn't read {path}."))?;
        prompt = with_log(prompt, &log);
    }
    out.extend(passed);
    out.push("--".into());
    out.push(prompt);
    Ok(out)
}

#[cfg(test)]
#[path = "followup_tests.rs"]
mod tests;
