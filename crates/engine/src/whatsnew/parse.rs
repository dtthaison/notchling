use super::{Group, Kind, Release};

#[derive(Default)]
struct Reader {
    releases: Vec<Release>,
    release: Option<Release>,
    kind: Option<Kind>,
    item: Option<String>,
}

impl Reader {
    fn flush_item(&mut self) {
        let Some(item) = self.item.take() else {
            return;
        };
        let Some(release) = self.release.as_mut() else {
            return;
        };
        if item.is_empty() {
            return;
        }
        let kind = self
            .kind
            .clone()
            .unwrap_or_else(|| Kind::Other(String::new()));
        match release.groups.iter_mut().find(|g| g.kind == kind) {
            Some(group) => group.items.push(item),
            None => release.groups.push(Group {
                kind,
                items: vec![item],
            }),
        }
    }

    fn flush_release(&mut self) {
        self.flush_item();
        if let Some(release) = self.release.take() {
            if release.groups.iter().any(|g| !g.items.is_empty()) {
                self.releases.push(release);
            }
        }
        self.kind = None;
    }

    fn start_release(&mut self, heading: &str) {
        self.flush_release();
        let (version, date) = match heading.split_once(']') {
            Some((version, rest)) => (version, rest.trim().trim_start_matches('-').trim()),
            None => (heading, ""),
        };
        let version = version.trim();
        if version.is_empty() || version.eq_ignore_ascii_case("unreleased") {
            return;
        }
        self.release = Some(Release {
            version: version.to_string(),
            date: date.to_string(),
            groups: Vec::new(),
        });
    }

    fn line(&mut self, line: &str) {
        if let Some(heading) = line.strip_prefix("## [") {
            self.start_release(heading);
        } else if let Some(heading) = line.strip_prefix("### ") {
            self.flush_item();
            self.kind = Some(kind_of(heading));
        } else if let Some(bullet) = line.strip_prefix("- ") {
            self.flush_item();
            self.item = Some(bullet.trim().to_string());
        } else if line.starts_with(char::is_whitespace) && !line.trim().is_empty() {
            if let Some(item) = self.item.as_mut() {
                if !item.is_empty() {
                    item.push(' ');
                }
                item.push_str(line.trim());
            }
        } else {
            self.flush_item();
        }
    }
}

fn kind_of(heading: &str) -> Kind {
    let heading = heading.trim();
    match heading.to_ascii_lowercase().as_str() {
        "added" => Kind::Added,
        "changed" => Kind::Changed,
        "fixed" => Kind::Fixed,
        "removed" => Kind::Removed,
        "deprecated" => Kind::Deprecated,
        "security" => Kind::Security,
        _ => Kind::Other(heading.to_string()),
    }
}

pub fn parse(text: &str) -> Vec<Release> {
    let mut reader = Reader::default();
    for line in text.lines() {
        reader.line(line.trim_end());
    }
    reader.flush_release();
    reader.releases
}

fn strip_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let link = after.find("](").and_then(|mid| {
            if after[..mid].contains('[') {
                return None;
            }
            after[mid + 2..].find(')').map(|end| (mid, mid + 2 + end))
        });
        match link {
            Some((mid, end)) => {
                out.push_str(&rest[..open]);
                out.push_str(&after[..mid]);
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn plain(item: &str) -> String {
    strip_links(item).replace("**", "").replace('`', "")
}
