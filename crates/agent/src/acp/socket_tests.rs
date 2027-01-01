use super::*;
use std::sync::mpsc::channel;

fn home(name: &str) -> PathBuf {
    let dir = notchling_engine::test_tmp::short_temp()
        .join(format!("nlsl-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("run")).unwrap();
    dir
}

#[test]
fn only_a_peer_of_the_same_user_is_admitted() {
    assert!(admits(Some(501), 501));
    assert!(!admits(Some(0), 501));
    assert!(!admits(Some(502), 501));
    assert!(!admits(None, 501));
}

#[test]
fn the_socket_is_private_and_goes_away_with_its_owner() {
    let home = home("mode");
    let listening = Listening::bind(&home, "abc", |_| {}).unwrap();
    let path = listening.path().to_path_buf();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    drop(listening);
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_client_of_this_user_is_handed_over() {
    let home = home("hand");
    let (tx, rx) = channel();
    let listening = Listening::bind(&home, "abc", move |stream| {
        let _ = tx.send(stream);
    })
    .unwrap();
    let _client = UnixStream::connect(listening.path()).unwrap();
    assert!(rx.recv_timeout(Duration::from_secs(10)).is_ok());
    drop(listening);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_stale_socket_is_replaced_and_a_live_one_is_not() {
    let home = home("stale");
    let path = sock_path(&home, "abc").unwrap();
    drop(UnixListener::bind(&path).unwrap());
    assert!(path.exists());
    let first = Listening::bind(&home, "abc", |_| {}).unwrap();
    assert!(Listening::bind(&home, "abc", |_| {}).is_none());
    drop(first);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_home_too_deep_for_a_socket_binds_nothing() {
    let deep = PathBuf::from(format!("/tmp/{}", "d".repeat(120)));
    assert!(Listening::bind(&deep, "abc", |_| {}).is_none());
}

#[test]
fn a_file_in_the_sockets_place_is_left_alone() {
    let home = home("file");
    let path = sock_path(&home, "abc").unwrap();
    std::fs::write(&path, "keep").unwrap();
    assert!(Listening::bind(&home, "abc", |_| {}).is_none());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_symlink_in_the_sockets_place_is_not_followed() {
    let home = home("link");
    let target = home.join("target.txt");
    std::fs::write(&target, "keep").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();
    let path = sock_path(&home, "abc").unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert!(Listening::bind(&home, "abc", |_| {}).is_none());
    assert!(std::fs::symlink_metadata(&path)
        .unwrap()
        .file_type()
        .is_symlink());
    let mode = std::fs::metadata(&target).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o644);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn an_owner_does_not_remove_a_socket_that_replaced_its_own() {
    let home = home("swap");
    let first = Listening::bind(&home, "abc", |_| {}).unwrap();
    let path = first.path().to_path_buf();
    std::fs::remove_file(&path).unwrap();
    let second = Listening::bind(&home, "abc", |_| {}).unwrap();
    drop(first);
    assert!(path.exists());
    drop(second);
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn no_scratch_folder_is_left_behind() {
    let home = home("nest");
    let listening = Listening::bind(&home, "abc", |_| {}).unwrap();
    let names: Vec<String> = std::fs::read_dir(home.join("run"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(names.len(), 1, "{names:?}");
    drop(listening);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn every_home_that_gets_a_socket_path_can_bind_it() {
    for pad in 60..=100 {
        let home = notchling_engine::test_tmp::short_temp().join(format!(
            "nlsl-{}-{}",
            std::process::id(),
            "h".repeat(pad)
        ));
        std::fs::create_dir_all(home.join("run")).unwrap();
        let named = sock_path(&home, "s1").is_some();
        let bound = Listening::bind(&home, "s1", |_| {}).is_some();
        let _ = std::fs::remove_dir_all(&home);
        assert_eq!(
            named,
            bound,
            "a run folder of {} bytes",
            home.join("run").as_os_str().len()
        );
    }
}
