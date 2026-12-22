use super::*;

const ANOTHER_PROGRAM: &CStr = c"/usr/bin/security";

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFTypeArrayCallBacks: [usize; 5];
    fn CFArrayCreate(
        allocator: Ref,
        values: *const Ref,
        count: isize,
        callbacks: *const [usize; 5],
    ) -> Ref;
    fn CFStringCreateWithCString(allocator: Ref, text: *const c_char, encoding: u32) -> Ref;
}

#[link(name = "Security", kind = "framework")]
extern "C" {
    static kSecACLAuthorizationPartitionID: Ref;
    fn SecACLCreateWithSimpleContents(
        access: Ref,
        apps: Ref,
        description: Ref,
        prompt: u16,
        acl: *mut Ref,
    ) -> Status;
    fn SecACLUpdateAuthorizations(acl: Ref, authorizations: Ref) -> Status;
    fn SecAccessCreate(descriptor: Ref, trusted: Ref, access: *mut Ref) -> Status;
}

fn string(text: &str) -> Owned {
    let text = CString::new(text).unwrap();
    Owned(unsafe { CFStringCreateWithCString(null(), text.as_ptr(), UTF8) })
}

fn array(refs: &[Ref]) -> Owned {
    Owned(unsafe {
        CFArrayCreate(
            null(),
            refs.as_ptr(),
            refs.len() as isize,
            &raw const kCFTypeArrayCallBacks,
        )
    })
}

fn in_memory_access(apps: &[&Owned], team: Option<&str>) -> Owned {
    let refs: Vec<Ref> = apps.iter().map(|a| a.0).collect();
    let (name, trusted) = (string("notchling test"), array(&refs));
    let access = copy(|out| unsafe { SecAccessCreate(name.0, trusted.0, out) }).unwrap();
    if let Some(team) = team {
        let plist = format!(
            "<plist><dict><key>Partitions</key><array><string>teamid:{team}</string></array></dict></plist>"
        );
        let hex: String = plist.bytes().map(|b| format!("{b:02x}")).collect();
        let hex = string(&hex);
        let acl =
            copy(|out| unsafe { SecACLCreateWithSimpleContents(access.0, null(), hex.0, 0, out) })
                .unwrap();
        let only = array(&[unsafe { kSecACLAuthorizationPartitionID }]);
        check(unsafe { SecACLUpdateAuthorizations(acl.0, only.0) }).unwrap();
    }
    access
}

#[test]
fn the_access_list_names_the_programs_and_the_team_trusted_to_read() {
    let mine = trusted_app(None).unwrap();
    let other = trusted_app(Some(ANOTHER_PROGRAM)).unwrap();
    let me = Me {
        team: Some("TEAM".into()),
        ..me()
    };
    let verdict = |apps: &[&Owned], team| {
        let acls = acls_of(in_memory_access(apps, team).0).unwrap();
        trust::refusal(&acls, &me)
    };
    assert_eq!(verdict(&[&mine], Some("TEAM")), None);
    assert_eq!(verdict(&[&mine], None), Some(Foreign::NoPartition));
    assert_eq!(
        verdict(&[&mine], Some("OTHER")),
        Some(Foreign::OtherPartition)
    );
    assert_eq!(
        verdict(&[&mine, &other], Some("TEAM")),
        Some(Foreign::OtherProgram)
    );
}

#[test]
fn a_test_binary_is_signed_by_no_team() {
    assert_eq!(own_team(), None);
    assert!(!signed_by_a_team());
}

#[test]
fn only_the_login_keychain_under_the_home_is_opened() {
    let item = SecurityItem::new(Path::new("/nowhere/me"), "s", "a");
    assert_eq!(
        item.keychain,
        Path::new("/nowhere/me/Library/Keychains/login.keychain-db")
    );
}

#[test]
fn the_account_home_does_not_follow_the_environment() {
    const CHILD: &str = "NOTCHLING_TEST_ACCOUNT_HOME";
    let home = account_home().unwrap();
    if let Some(parents) = std::env::var_os(CHILD) {
        assert_eq!(std::env::var_os("HOME"), Some("/nowhere/else".into()));
        assert_eq!(home, Path::new(&parents));
        return;
    }
    let name = "remembered_access::tests::the_account_home_does_not_follow_the_environment";
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name])
        .env("HOME", "/nowhere/else")
        .env(CHILD, &home)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success(), "{said}");
    assert!(said.contains("1 passed"), "{said}");
}
