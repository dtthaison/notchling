use super::*;
use std::sync::mpsc::channel;

fn home(name: &str) -> PathBuf {
    let dir = PathBuf::from(format!("/tmp/nlsl-{name}-{}", std::process::id()));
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
