use super::headers_helper::{run, Ask, Why, LIMIT};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn ask(folder: &Path, command: &str, limit: Duration) -> Result<Vec<(String, String)>, Why> {
    let env = BTreeMap::from([("PATH".to_string(), "/bin:/usr/bin".to_string())]);
    let cancel = AtomicBool::new(false);
    run(&Ask {
        command,
        name: "web",
        url: "https://a.test/mcp",
        folder,
        env: &env,
        limit,
        cancel: &cancel,
    })
}

fn pair(name: &str, value: &str) -> (String, String) {
    (name.to_string(), value.to_string())
}

fn running(pid: &str) -> bool {
    Command::new("/bin/kill")
        .args(["-0", pid])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[test]
fn a_command_that_prints_headers_gives_them() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("give.sh"),
        "printf '{\"Authorization\":\"Bearer abc\",\"X-Team\":\"one\"}\\n'\n",
    )
    .unwrap();
    assert_eq!(
        ask(dir.path(), "/bin/sh ./give.sh", LIMIT),
        Ok(vec![
            pair("Authorization", "Bearer abc"),
            pair("X-Team", "one")
        ])
    );
    assert_eq!(ask(dir.path(), "echo '{}'", LIMIT), Ok(Vec::new()));
}

#[test]
fn each_failure_says_only_what_our_own_code_saw() {
    let dir = tempfile::tempdir().unwrap();
    let cases = [
        ("echo marker-printed; exit 3", Why::Exit(Some(3))),
        ("echo marker-printed; kill -KILL $$", Why::Exit(None)),
        ("echo marker-printed", Why::Shape),
        ("echo '[\"marker-printed\"]'", Why::Shape),
        ("echo '{\"marker-printed\": 1}'", Why::Shape),
        (
            "printf '%s' '{\"X\": \"marker-printed\\nsecond\"}'",
            Why::Shape,
        ),
        ("echo '{\"marker printed\": \"v\"}'", Why::Shape),
        (
            "printf '{\"X\":\"'; head -c 71680 /dev/zero | tr '\\0' a; printf '\"}'",
            Why::Shape,
        ),
    ];
    for (command, why) in cases {
        assert_eq!(ask(dir.path(), command, LIMIT), Err(why), "{command}");
        assert!(!why.to_string().contains("marker"), "{why}");
    }
    assert_eq!(Why::Exit(Some(3)).to_string(), "failed (exit 3)");
    assert_eq!(Why::Exit(None).to_string(), "failed (stopped by a signal)");
    assert_eq!(Why::Timeout.to_string(), "didn't finish in 10 seconds");
}

#[test]
fn a_command_that_takes_too_long_leaves_no_process() {
    let dir = tempfile::tempdir().unwrap();
    let command = "echo $$ > self; sleep 30 & echo $! > child; wait";
    let started = Instant::now();
    assert_eq!(
        ask(dir.path(), command, Duration::from_millis(200)),
        Err(Why::Timeout)
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    let pids: Vec<String> = ["self", "child"]
        .iter()
        .map(|name| {
            std::fs::read_to_string(dir.path().join(name))
                .unwrap()
                .trim()
                .to_string()
        })
        .collect();
    let end = Instant::now() + Duration::from_secs(2);
    while pids.iter().any(|pid| running(pid)) && Instant::now() < end {
        std::thread::yield_now();
    }
    assert!(!pids.iter().any(|pid| running(pid)), "{pids:?}");
}

#[test]
fn a_child_that_keeps_stdout_open_doesnt_hang() {
    let dir = tempfile::tempdir().unwrap();
    let started = Instant::now();
    assert_eq!(
        ask(dir.path(), "sleep 30 & echo '{\"X\":\"y\"}'", LIMIT),
        Ok(vec![pair("X", "y")])
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_cancelled_run_stops_the_command() {
    let env = BTreeMap::new();
    let cancel = AtomicBool::new(true);
    let dir = tempfile::tempdir().unwrap();
    let ask = Ask {
        command: "echo '{}'",
        name: "web",
        url: "https://a.test/mcp",
        folder: dir.path(),
        env: &env,
        limit: LIMIT,
        cancel: &cancel,
    };
    assert_eq!(run(&ask), Err(Why::Cancelled));
}

#[test]
fn the_command_gets_the_server_and_only_the_given_environment() {
    let dir = tempfile::tempdir().unwrap();
    let command = "printf '{\"A\":\"%s\",\"B\":\"%s\",\"C\":\"%s\",\"D\":\"%s\",\"E\":\"%s\"}' \
                   \"$CLAUDE_CODE_MCP_SERVER_NAME\" \"$CLAUDE_CODE_MCP_SERVER_URL\" \
                   \"$NOTCHLING_MCP_SERVER_NAME\" \"$NOTCHLING_MCP_SERVER_URL\" \"${CARGO_MANIFEST_DIR:-none}\"";
    assert_eq!(
        ask(dir.path(), command, LIMIT),
        Ok(vec![
            pair("A", "web"),
            pair("B", "https://a.test/mcp"),
            pair("C", "web"),
            pair("D", "https://a.test/mcp"),
            pair("E", "none"),
        ])
    );
}
