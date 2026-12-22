pub const DECRYPT: &str = "ACLAuthorizationDecrypt";
pub const ANY: &str = "ACLAuthorizationAny";
pub const PARTITIONS: &str = "ACLAuthorizationPartitionID";
const READS: [&str; 4] = [
    DECRYPT,
    ANY,
    "ACLAuthorizationExportClear",
    "ACLAuthorizationExportWrapped",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Acl {
    pub authorizations: Vec<String>,
    pub apps: Option<Vec<String>>,
    pub description: String,
}

impl Acl {
    fn names(&self, wanted: &[&str]) -> bool {
        self.authorizations
            .iter()
            .any(|a| wanted.contains(&a.as_str()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Me {
    pub paths: Vec<String>,
    pub team: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foreign {
    Unknown,
    AnyProgram,
    OtherProgram,
    NoPartition,
    OtherPartition,
}

pub fn refusal(acls: &[Acl], me: &Me) -> Option<Foreign> {
    let mut readers = 0;
    for acl in acls {
        if !acl.names(&READS) {
            continue;
        }
        readers += 1;
        let Some(apps) = &acl.apps else {
            return Some(Foreign::AnyProgram);
        };
        let mine = |app: &String| me.paths.iter().any(|p| same_path(p, app));
        if !apps.iter().all(mine) {
            return Some(Foreign::OtherProgram);
        }
    }
    if readers == 0 {
        return Some(Foreign::Unknown);
    }
    let marked = partitions_in(acls);
    if marked.is_empty() {
        return Some(Foreign::NoPartition);
    }
    let mine = me.team.as_ref().map(|team| format!("teamid:{team}"));
    let only_mine = marked.iter().all(|p| p.is_some() && *p == mine);
    (!only_mine).then_some(Foreign::OtherPartition)
}

pub fn partitions_in(acls: &[Acl]) -> Vec<Option<String>> {
    acls.iter()
        .filter(|acl| acl.names(&[PARTITIONS]))
        .flat_map(|acl| match partitions(&acl.description) {
            Some(all) if !all.is_empty() => all.into_iter().map(Some).collect(),
            _ => vec![None],
        })
        .collect()
}

fn same_path(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

fn partitions(description: &str) -> Option<Vec<String>> {
    let text = description.trim();
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect();
    let plist = String::from_utf8(bytes?).ok()?;
    let (_, after) = plist.split_once("<key>Partitions</key>")?;
    let (list, _) = after.split_once("</array>")?;
    list.split("<string>")
        .skip(1)
        .map(|s| s.split_once("</string>").map(|(p, _)| p.to_owned()))
        .collect()
}

#[cfg(test)]
#[path = "remembered_trust_tests.rs"]
mod tests;
