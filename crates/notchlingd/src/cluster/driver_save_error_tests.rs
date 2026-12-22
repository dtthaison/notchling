use crate::cluster_testkit::{node, Dir, Opts, TestNode};
use notchling_cluster::persist;
use notchling_cluster_net::MemNet;
use serde_json::Value;
use std::path::Path;
use std::time::{Duration, Instant};

const BLOCK: &str = "CREATE TRIGGER no_saves BEFORE INSERT ON journal
     BEGIN SELECT RAISE(ABORT, 'blocked'); END;";

fn blocked_node(dir: &Dir) -> TestNode {
    let cluster = dir.path().join("cluster");
    std::fs::create_dir_all(&cluster).unwrap();
    persist::save_held(&cluster, &Default::default()).unwrap();
    rusqlite::Connection::open(cluster.join(notchling_engine::cluster_db::CLUSTER_DB))
        .unwrap()
        .execute_batch(BLOCK)
        .unwrap();
    let mut opts = Opts::named("stuck");
    opts.cluster_dir = Some(cluster);
    node(&MemNet::new(), opts)
}

fn unblock(cluster: &Path) {
    rusqlite::Connection::open(cluster.join(notchling_engine::cluster_db::CLUSTER_DB))
        .unwrap()
        .execute_batch("DROP TRIGGER no_saves")
        .unwrap();
}

fn failed_create(n: &TestNode) {
    let err = n.node.create("c").unwrap_err();
    assert!(err.message.contains("saving the cluster failed"), "{err:?}");
    let status = n.node.status();
    assert_eq!(status["cluster"], Value::Null, "{status}");
}

#[test]
fn a_save_error_clears_once_cluster_db_is_writable_again() {
    let dir = Dir::new("save-error-heals");
    let n = blocked_node(&dir);
    failed_create(&n);
    unblock(&dir.path().join("cluster"));
    let until = Instant::now() + Duration::from_secs(5);
    while n.node.status()["error"] != Value::Null && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    let status = n.node.status();
    assert_eq!(status["error"], Value::Null, "{status}");
    assert_eq!(status["cluster"], Value::Null, "{status}");
    n.node.create("c").unwrap();
    let status = n.node.status();
    assert_eq!(status["error"], Value::Null, "{status}");
    assert!(status["cluster"].is_object(), "{status}");
}

#[test]
fn a_save_error_clears_on_the_next_successful_save() {
    let dir = Dir::new("save-error-next");
    let n = blocked_node(&dir);
    failed_create(&n);
    unblock(&dir.path().join("cluster"));
    n.node.create("c").unwrap();
    let status = n.node.status();
    assert_eq!(status["error"], Value::Null, "{status}");
    assert!(status["cluster"].is_object(), "{status}");
}

#[test]
fn a_save_error_stays_while_the_cluster_folder_is_unusable() {
    let blocker = Dir::new("save-error-file");
    let file = blocker.path().join("not-a-folder");
    std::fs::write(&file, b"x").unwrap();
    let mut opts = Opts::named("nosave");
    opts.cluster_dir = Some(file);
    let n = node(&MemNet::new(), opts);
    assert!(n.node.create("c").is_err());
    std::thread::sleep(Duration::from_millis(300));
    let status = n.node.status();
    assert!(
        status["error"]
            .as_str()
            .is_some_and(|e| e.starts_with("saving the cluster failed")),
        "{status}"
    );
}
