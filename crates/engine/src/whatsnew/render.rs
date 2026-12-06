use super::{plain, Release};
use serde_json::{json, Value};

pub fn json(release: &Release) -> Value {
    let groups: Vec<Value> = release
        .groups
        .iter()
        .map(|group| {
            let items: Vec<String> = group.items.iter().map(|item| plain(item)).collect();
            json!({
                "kind": group.kind.key(),
                "title": group.kind.title(),
                "items": items,
            })
        })
        .collect();
    json!({
        "version": release.version,
        "date": release.date,
        "groups": groups,
    })
}

pub fn text(release: &Release) -> String {
    let mut out = if release.date.is_empty() {
        format!("Notchling {}\n", release.version)
    } else {
        format!("Notchling {} ({})\n", release.version, release.date)
    };
    for group in &release.groups {
        out.push('\n');
        out.push_str(group.kind.title());
        out.push('\n');
        for item in &group.items {
            out.push_str("- ");
            out.push_str(&plain(item));
            out.push('\n');
        }
    }
    out
}
