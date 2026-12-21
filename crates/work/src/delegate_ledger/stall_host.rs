const STARTED: &str = r#"{"type":"thread.started","thread_id":"019e-s1"}"#;
const MESSAGE: &str =
    r#"{"type":"item.completed","item":{"type":"agent_message","text":"Looks fine."}}"#;
const DONE: &str = r#"{"type":"turn.completed","usage":{"input_tokens":10,"output_tokens":5}}"#;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

#[path = "command_stall_tests.rs"]
mod stall;
