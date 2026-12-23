#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub job: String,
    pub worktree: Option<String>,
    pub why: String,
}

fn quoted(line: &str) -> Option<String> {
    let start = line.find(['“', '"'])?;
    let opener = line[start..].chars().next()?;
    let rest = &line[start + opener.len_utf8()..];
    let end = rest.find(['”', '"'])?;
    let path = rest[..end].trim();
    (!path.is_empty()).then(|| path.to_string())
}

pub fn kept_in(text: &str) -> Option<Kept> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let head = lines.find(|line| line.starts_with("kept "))?;
    let job = head.split_whitespace().nth(1)?.to_string();
    let why = lines.next().unwrap_or_default().to_string();
    Some(Kept {
        job,
        worktree: quoted(head),
        why,
    })
}
