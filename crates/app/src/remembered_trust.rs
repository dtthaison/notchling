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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Me {
    pub paths: Vec<String>,
    pub partitions: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foreign {
    Unknown,
    AnyProgram,
    OtherProgram,
    OtherPartition,
}

pub fn refusal(acls: &[Acl], me: &Me) -> Option<Foreign> {
    let mut readers = 0;
    for acl in acls {
        let names = |wanted: &[&str]| {
            acl.authorizations
                .iter()
                .any(|a| wanted.contains(&a.as_str()))
        };
        if names(&READS) {
            readers += 1;
            let Some(apps) = &acl.apps else {
                return Some(Foreign::AnyProgram);
            };
            let mine = |app: &String| me.paths.iter().any(|p| same_path(p, app));
            if !apps.iter().all(mine) {
                return Some(Foreign::OtherProgram);
            }
        }
        if names(&[PARTITIONS]) && !me.partitions.is_empty() {
            let only_mine = partitions(&acl.description).is_some_and(|all| {
                !all.is_empty() && all.iter().all(|p| me.partitions.contains(p))
            });
            if !only_mine {
                return Some(Foreign::OtherPartition);
            }
        }
    }
    (readers == 0).then_some(Foreign::Unknown)
}

fn same_path(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

pub fn partitions(description: &str) -> Option<Vec<String>> {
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
