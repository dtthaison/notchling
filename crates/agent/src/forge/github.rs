use crate::shell_paths::option_values;

pub(crate) const CLI: &str = "gh";

pub(crate) enum Download {
    Files(Vec<String>),
    Dir(Option<String>),
}

pub(crate) fn release_download(args: &[String]) -> Option<Download> {
    let plain = args
        .iter()
        .filter(|a| !a.starts_with('-'))
        .collect::<Vec<_>>();
    if plain.len() < 2 || plain[0] != "release" || plain[1] != "download" {
        return None;
    }
    let named = option_values(args, &['O'], &["--output"]);
    if !named.is_empty() {
        return Some(Download::Files(named));
    }
    Some(Download::Dir(option_values(args, &['D'], &["--dir"]).pop()))
}

pub(crate) fn clones_repo(args: &[String], at: usize) -> bool {
    args.iter().take(at).any(|a| a == "repo")
}
