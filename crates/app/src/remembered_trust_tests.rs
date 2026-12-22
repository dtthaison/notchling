use super::*;

const APP: &str = "Applications/Notchling.app";
const OTHER: &str = "usr/bin/security";

fn me() -> Me {
    Me {
        paths: vec![APP.to_owned()],
        team: Some("TEAM".to_owned()),
    }
}

fn hex(partitions: &[&str]) -> String {
    let list: String = partitions
        .iter()
        .map(|p| format!("<string>{p}</string>"))
        .collect();
    format!("<plist><dict><key>Partitions</key><array>{list}</array></dict></plist>")
        .bytes()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn acl(authorization: &str, apps: Option<&[&str]>, description: &str) -> Acl {
    Acl {
        authorizations: vec![authorization.to_owned()],
        apps: apps.map(|a| a.iter().map(|s| (*s).to_owned()).collect()),
        description: description.to_owned(),
    }
}

fn ours() -> Vec<Acl> {
    vec![
        acl("ACLAuthorizationEncrypt", None, "switches"),
        acl(DECRYPT, Some(&[APP]), "switches"),
        acl(PARTITIONS, None, &hex(&["teamid:TEAM"])),
    ]
}

#[test]
fn the_item_this_app_made_is_used() {
    assert_eq!(refusal(&ours(), &me()), None);
}

#[test]
fn an_item_with_no_partition_entry_is_refused() {
    let mut acls = ours();
    acls.truncate(2);
    assert_eq!(refusal(&acls, &me()), Some(Foreign::NoPartition));
}

#[test]
fn a_build_no_team_signed_accepts_no_item() {
    let nobody = Me { team: None, ..me() };
    assert_eq!(refusal(&ours(), &nobody), Some(Foreign::OtherPartition));
    let mut acls = ours();
    acls[2] = acl(PARTITIONS, None, "not hex");
    assert_eq!(refusal(&acls, &nobody), Some(Foreign::OtherPartition));
}

#[test]
fn an_item_any_program_may_read_is_refused() {
    for authorization in [DECRYPT, ANY, "ACLAuthorizationExportClear"] {
        let mut acls = ours();
        acls.push(acl(authorization, None, "switches"));
        assert_eq!(refusal(&acls, &me()), Some(Foreign::AnyProgram));
    }
}

#[test]
fn an_item_another_program_is_trusted_to_read_is_refused() {
    let mut acls = ours();
    acls[1] = acl(DECRYPT, Some(&[APP, OTHER]), "switches");
    assert_eq!(refusal(&acls, &me()), Some(Foreign::OtherProgram));
}

#[test]
fn an_item_naming_this_app_but_made_by_another_tool_is_refused() {
    for partitions in [
        &["apple-tool:"][..],
        &["teamid:TEAM", "apple-tool:"],
        &["teamid:OTHER"],
        &["cdhash:ab"],
        &[],
    ] {
        let mut acls = ours();
        acls[2] = acl(PARTITIONS, None, &hex(partitions));
        assert_eq!(
            refusal(&acls, &me()),
            Some(Foreign::OtherPartition),
            "{partitions:?}"
        );
    }
    let mut acls = ours();
    acls[2] = acl(PARTITIONS, None, "not hex");
    assert_eq!(refusal(&acls, &me()), Some(Foreign::OtherPartition));
}

#[test]
fn an_access_list_that_names_no_reader_is_refused() {
    assert_eq!(refusal(&[], &me()), Some(Foreign::Unknown));
}
