use super::*;

#[test]
fn this_process_is_alive_and_a_child_names_it_as_parent() {
    let me = std::process::id();
    assert!(RealPids.start_of(me).is_some());
    let mut child = std::process::Command::new("/bin/sleep")
        .arg("5")
        .spawn()
        .expect("starts");
    let pid = child.id();
    assert_eq!(RealPids.parent_of(pid), Some(me));
    assert!(RealPids.start_of(pid).is_some());
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(RealPids.start_of(pid), None);
}
