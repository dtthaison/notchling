use super::diff_scan::{scan, Entry, Finding, Reason, Scan, MAX_FILES};
use super::outputs_scan::has_secret;
use super::proof::{CommitRole, ProofCommit};
use super::worktrees::{checkout_git_dir, BotGit, Worktree, Worktrees, OUTPUT_LIMIT};
use super::write_fence::looks_like_test;
use super::zone::ZoneSet;
use std::time::Duration;

pub const SUBJECT_MAX: usize = 72;
const GIT_TIMEOUT: Duration = Duration::from_secs(30);
const MODEL_MAX: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Author {
    pub name: String,
    pub email: String,
}

pub struct CommitRequest<'a> {
    pub branch: &'a str,
    pub issue: u64,
    pub title: &'a str,
    pub model: &'a str,
    pub author: &'a Author,
    pub fix_role: CommitRole,
    pub zones: Option<&'a ZoneSet>,
    pub named: &'a [String],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommitError {
    Branch,
    Git,
    Author,
    Refused(Vec<Finding>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Committed {
    pub head: String,
    pub commits: Vec<ProofCommit>,
}

pub fn branch_ok(branch: &str) -> bool {
    let Some(rest) = branch.strip_prefix("agent/") else {
        return false;
    };
    let Some((number, slug)) = rest.split_once('-') else {
        return false;
    };
    (1..=9).contains(&number.len())
        && number.bytes().all(|b| b.is_ascii_digit())
        && (1..=60).contains(&slug.len())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--")
}

fn one_line(text: &str, max: usize) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(max).collect()
}

fn model_ok(model: &str) -> String {
    let clean = model
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '/'));
    if clean && !model.is_empty() && model.len() <= MODEL_MAX {
        model.to_string()
    } else {
        "unknown".to_string()
    }
}

pub fn message(role: CommitRole, issue: u64, title: &str, model: &str) -> String {
    let head = match role {
        CommitRole::Test => format!("Add a test for #{issue}: "),
        CommitRole::Fix => format!("Fix #{issue}: "),
        CommitRole::ReviewFix => format!("Address review of #{issue}: "),
        CommitRole::CiFix => format!("Fix checks for #{issue}: "),
    };
    let room = SUBJECT_MAX.saturating_sub(head.chars().count());
    let title = one_line(title, room);
    let subject = if title.is_empty() {
        head.trim_end_matches([':', ' ']).to_string()
    } else {
        format!("{head}{title}")
    };
    format!(
        "{subject}\n\nAgent-Model: {}\nRefs #{issue}\n",
        model_ok(model)
    )
}

pub fn declares_tests_only(added: &[&str]) -> bool {
    !added.is_empty()
        && added.iter().all(|line| {
            let line = line.trim();
            if line == "#[cfg(test)]" {
                return true;
            }
            if let Some(path) = line.strip_prefix("#[path = \"") {
                return path.ends_with("\"]") && path.contains("test");
            }
            let module = ["mod ", "pub mod ", "pub(crate) mod ", "pub(super) mod "]
                .iter()
                .find_map(|start| line.strip_prefix(start));
            module.is_some_and(|name| {
                name.strip_suffix(';').is_some_and(|name| {
                    name.contains("test") && !name.contains(char::is_whitespace)
                })
            })
        })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Split {
    pub tests: Vec<String>,
    pub fix: Vec<String>,
}

pub fn split(entries: &[Entry], declares: &dyn Fn(&str) -> bool) -> Split {
    let mut tests: Vec<String> = Vec::new();
    let mut fix: Vec<String> = Vec::new();
    let mut declared: Vec<String> = Vec::new();
    for e in entries {
        if e.status == 'A' && looks_like_test(&e.path) {
            tests.push(e.path.clone());
        } else if e.status == 'M'
            && e.path.ends_with(".rs")
            && e.deleted == Some(0)
            && declares(&e.path)
        {
            declared.push(e.path.clone());
        } else {
            fix.push(e.path.clone());
        }
    }
    if tests.is_empty() {
        fix.append(&mut declared);
        return Split { tests, fix };
    }
    tests.append(&mut declared);
    Split { tests, fix }
}

fn raw_entries(raw: &str, numstat: &str) -> Option<Vec<Entry>> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut parts = raw.split_terminator('\0');
    while let Some(meta) = parts.next() {
        let path = parts.next()?;
        let mut fields = meta.strip_prefix(':')?.split(' ');
        let old_mode = fields.next()?.to_string();
        let new_mode = fields.next()?.to_string();
        fields.next()?;
        fields.next()?;
        let status = fields.next()?.chars().next()?;
        entries.push(Entry {
            path: path.to_string(),
            status,
            old_mode,
            new_mode,
            added: Some(0),
            deleted: Some(0),
        });
    }
    for record in numstat.split_terminator('\0') {
        let mut fields = record.splitn(3, '\t');
        let added = fields.next()?;
        let deleted = fields.next()?;
        let path = fields.next()?;
        let entry = entries.iter_mut().find(|e| e.path == path)?;
        entry.added = added.parse().ok();
        entry.deleted = deleted.parse().ok();
    }
    Some(entries)
}

fn added_lines(patch: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut in_hunk = false;
    for line in patch.lines() {
        if line.starts_with("diff --git ") {
            in_hunk = false;
        } else if line.starts_with("@@ ") {
            in_hunk = true;
        } else if let Some(added) = line.strip_prefix('+').filter(|_| in_hunk) {
            lines.push(added);
        }
    }
    lines
}

fn name_the_secrets(findings: &mut Vec<Finding>, entries: &[Entry], patch: &str) {
    if !findings.iter().any(|f| f.reason == Reason::Secret) {
        return;
    }
    let named: Vec<Finding> = patch
        .split("\ndiff --git ")
        .zip(entries)
        .filter(|(part, _)| has_secret(&added_lines(part).join("\n")))
        .map(|(_, entry)| Finding {
            reason: Reason::Secret,
            path: Some(entry.path.clone()),
        })
        .collect();
    if !named.is_empty() {
        findings.retain(|f| f.reason != Reason::Secret);
        findings.extend(named);
    }
}

impl Worktrees {
    pub fn commit(
        &self,
        tree: &Worktree,
        req: &CommitRequest<'_>,
    ) -> Result<Committed, CommitError> {
        if !branch_ok(req.branch) {
            return Err(CommitError::Branch);
        }
        let identity = [req.author.name.as_str(), req.author.email.as_str()];
        if identity.iter().any(|v| {
            v.is_empty()
                || v.len() > 200
                || v.chars().any(|c| c.is_control() || c == '<' || c == '>')
        }) {
            return Err(CommitError::Author);
        }
        let data = std::fs::canonicalize(&self.data).map_err(|_| CommitError::Git)?;
        let home = data.join("bots/git-home");
        let git = BotGit {
            home: &home,
            launcher: &*self.launcher,
            protocol: "",
        };
        checkout_git_dir(&tree.root, &tree.clone)
            .ok()
            .flatten()
            .ok_or(CommitError::Git)?;
        let root = tree.root.as_path();
        let run = |args: &[&str]| git.run(root, args, GIT_TIMEOUT).ok_or(CommitError::Git);
        match git.local(root, &["symbolic-ref", "-q", "--short", "HEAD"]) {
            Some(out) if out.output.trim_end_matches(['\r', '\n']) == req.branch => {}
            Some(_) => return Err(CommitError::Branch),
            None => {
                run(&["switch", "--create", req.branch, "--no-guess"])?;
            }
        }
        let original = run(&["rev-parse", "--verify", "HEAD^{commit}"])?;
        let original = original.output.trim();
        let finish = |result: Result<Committed, CommitError>| {
            if result.is_err() {
                run(&["reset", "--mixed", "-q", original])?;
            }
            result
        };
        if let Err(error) = run(&["add", "-A", "--"]) {
            return finish(Err(error));
        }
        let diff = |extra: &[&str]| {
            let mut args = vec![
                "diff",
                "--cached",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
            ];
            args.extend_from_slice(extra);
            args.push("HEAD");
            args.push("--");
            git.run(root, &args, GIT_TIMEOUT)
        };
        let Some(raw) = diff(&["--raw", "-z"]) else {
            return finish(Err(CommitError::Git));
        };
        let Some(numstat) = diff(&["--numstat", "-z"]) else {
            return finish(Err(CommitError::Git));
        };
        let Some(patch) = diff(&["-U0"]) else {
            return finish(Err(CommitError::Git));
        };
        if raw.output.len() >= OUTPUT_LIMIT {
            return finish(Err(CommitError::Git));
        }
        let Some(entries) = raw_entries(&raw.output, &numstat.output) else {
            return finish(Err(CommitError::Git));
        };
        if entries.is_empty() {
            return Ok(Committed {
                head: original.to_string(),
                commits: Vec::new(),
            });
        }
        let added = added_lines(&patch.output).join("\n");
        let mut findings = scan(&Scan {
            entries: &entries,
            added_text: &added,
            zones: req.zones,
            named: req.named,
        });
        if !findings.is_empty() {
            name_the_secrets(&mut findings, &entries, &patch.output);
            let refused: Vec<&str> = findings.iter().filter_map(|f| f.path.as_deref()).collect();
            if !refused.is_empty() {
                let mut put_back = vec![
                    "--literal-pathspecs",
                    "restore",
                    "--source=HEAD",
                    "--staged",
                    "--worktree",
                    "--",
                ];
                put_back.extend(refused);
                let _ = run(&put_back);
            }
            return finish(Err(CommitError::Refused(findings)));
        }
        let declares = |path: &str| {
            diff(&["-U0", "--", path]).is_some_and(|out| {
                let lines = added_lines(&out.output);
                declares_tests_only(&lines)
            })
        };
        let parts = if entries.len() <= MAX_FILES {
            split(&entries, &declares)
        } else {
            Split {
                tests: Vec::new(),
                fix: entries.iter().map(|e| e.path.clone()).collect(),
            }
        };
        let mut commits: Vec<ProofCommit> = Vec::new();
        let groups: Vec<(CommitRole, Option<&Vec<String>>)> = if parts.tests.is_empty() {
            vec![(req.fix_role, None)]
        } else if parts.fix.is_empty() {
            vec![(CommitRole::Test, None)]
        } else {
            vec![(CommitRole::Test, Some(&parts.tests)), (req.fix_role, None)]
        };
        finish((|| {
            for (role, only) in groups {
                if let Some(paths) = only {
                    run(&["reset", "-q"])?;
                    let mut add = vec!["--literal-pathspecs", "add", "-A", "--"];
                    add.extend(paths.iter().map(String::as_str));
                    run(&add)?;
                }
                let text = message(role, req.issue, req.title, req.model);
                let name = format!("user.name={}", req.author.name);
                let email = format!("user.email={}", req.author.email);
                run(&[
                    "-c",
                    "core.hooksPath=/dev/null",
                    "-c",
                    "core.fsmonitor=false",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    &name,
                    "-c",
                    &email,
                    "commit",
                    "--no-verify",
                    "--no-gpg-sign",
                    "--allow-empty-message",
                    "-m",
                    &text,
                ])?;
                if only.is_some() {
                    run(&["add", "-A", "--"])?;
                }
                let head = run(&["rev-parse", "--verify", "HEAD^{commit}"])?;
                commits.push(ProofCommit {
                    sha: head.output.trim().to_string(),
                    role,
                });
            }
            let head = commits
                .last()
                .map(|c| c.sha.clone())
                .ok_or(CommitError::Git)?;
            let clean = run(&["status", "--porcelain=v1", "-z"])?;
            if !clean.output.is_empty() {
                return Err(CommitError::Git);
            }
            Ok(Committed { head, commits })
        })())
    }
}

#[cfg(test)]
#[path = "commit_split_tests.rs"]
mod tests;
