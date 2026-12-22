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
    fn SecAccessCreate(descriptor: Ref, trusted: Ref, access: *mut Ref) -> Status;
}

fn in_memory_access(apps: &[&Owned]) -> Owned {
    let name =
        Owned(unsafe { CFStringCreateWithCString(null(), c"notchling test".as_ptr(), UTF8) });
    let refs: Vec<Ref> = apps.iter().map(|a| a.0).collect();
    let list = Owned(match refs.is_empty() {
        true => null(),
        false => unsafe {
            CFArrayCreate(
                null(),
                refs.as_ptr(),
                refs.len() as isize,
                &raw const kCFTypeArrayCallBacks,
            )
        },
    });
    copy(|out| unsafe { SecAccessCreate(name.0, list.0, out) }).unwrap()
}

#[test]
fn the_access_list_names_the_programs_trusted_to_read() {
    let mine = trusted_app(None).unwrap();
    let other = trusted_app(Some(ANOTHER_PROGRAM)).unwrap();
    let me = Me {
        paths: vec![app_path(mine.0).unwrap()],
        partitions: Vec::new(),
    };
    let alone = acls_of(in_memory_access(&[&mine]).0).unwrap();
    assert_eq!(trust::refusal(&alone, &me), None, "{alone:?}");
    let shared = acls_of(in_memory_access(&[&mine, &other]).0).unwrap();
    assert_eq!(
        trust::refusal(&shared, &me),
        Some(trust::Foreign::OtherProgram),
        "{shared:?}"
    );
}

#[test]
fn the_account_home_does_not_follow_the_environment() {
    let home = account_home().unwrap();
    assert!(home.is_absolute());
}
