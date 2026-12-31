use std::path::Path;

pub(super) const RUN_PREFIX: &str = "run-";
const VENDORED: &str = "[source.vendored-sources]";
const TO_VENDORED: &str = "replace-with = \"vendored-sources\"";

fn plain_registry(line: &str) -> bool {
    let value = line.strip_prefix("registry = \"");
    let value = value.and_then(|rest| rest.strip_suffix('"'));
    let plain = |c: char| c.is_ascii_graphic() && c != '"' && c != '\\';
    value.is_some_and(|value| !value.is_empty() && value.chars().all(plain))
}

fn all_vendored(text: &str) -> bool {
    let mut sources: Vec<(&str, usize)> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            sources.push((line, 0));
        } else if let Some((_, found)) = sources.last_mut() {
            *found += usize::from(line == TO_VENDORED);
        }
    }
    let vendored = |(head, found): &(&str, usize)| *found == usize::from(*head != VENDORED);
    sources.iter().all(vendored)
}

pub(super) fn vendored_config(output: &str, made: &Path) -> Option<String> {
    let at = output.find("[source.")?;
    let text = &output[at..];
    let made = made.to_string_lossy().replace('\\', "/");
    let directory = format!("directory = \"{made}\"");
    let clean = text.lines().all(|line| {
        let line = line.trim();
        line.is_empty()
            || line.starts_with("[source")
            || line == TO_VENDORED
            || line == directory
            || plain_registry(line)
            || line.starts_with("git =")
            || line.starts_with("branch =")
            || line.starts_with("tag =")
            || line.starts_with("rev =")
    });
    (clean && text.contains(VENDORED) && all_vendored(text)).then(|| text.to_string())
}

pub(super) fn clear_runs(scratch: &Path) {
    let Ok(entries) = std::fs::read_dir(scratch) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry.file_name().to_string_lossy().starts_with(RUN_PREFIX);
        let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if ours && folder {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}
