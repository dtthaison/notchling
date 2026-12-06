use crate::agent_runner::tests::{rig, Rig, A};
use notchling_local_api::ErrorCode;

const META: &str = r#"{"t":"meta","id":"a"}"#;
const QUEUED: &str =
    r#"{"t":"queued","id":"q1","text":"hi","delivery":"queue","source":"chat","outbox":"ob-1"}"#;
const USER: &str = r#"{"t":"user","id":"q1","text":"hi","source":"chat","outbox":"ob-1"}"#;
const DROPPED: &str = r#"{"t":"dropped","id":"q1","reason":"taken back"}"#;

fn write(r: &Rig, lines: &[&str]) {
    let path = format!("agent/sessions/2026/12/05/{A}.jsonl");
    r.dir.write(&path, &format!("{}\n", lines.join("\n")));
}

#[test]
fn a_closed_host_with_no_line_is_not_taken_back_as_if_delivered() {
    let r = rig(true, true);
    write(&r, &[META]);
    let e = r.hosts.take_back(A, "ob-1").unwrap_err();
    assert_eq!(e.code, ErrorCode::Failed);
    assert_eq!(e.message, "Notchling Agent isn't running that session.");
}

#[test]
fn a_closed_host_answers_from_the_transcript() {
    let r = rig(true, true);
    write(&r, &[META, QUEUED]);
    assert!(
        r.hosts.take_back(A, "ob-1").unwrap(),
        "queued can never run"
    );
    write(&r, &[META, QUEUED, DROPPED]);
    assert!(r.hosts.take_back(A, "ob-1").unwrap());
    write(&r, &[META, QUEUED, USER]);
    assert!(
        !r.hosts.take_back(A, "ob-1").unwrap(),
        "taken stays delivered"
    );
}
