#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use notchling_engine::vault::runner;
use std::collections::BTreeMap;

fn main() {
    notchling_agent::words::install();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(at) = args.iter().position(|a| a == "--") else {
        std::process::exit(2);
    };
    let home = std::env::var("HOME").unwrap_or_default();
    let text = std::fs::read_to_string(std::path::Path::new(&home).join("fake-vault.json"))
        .unwrap_or_default();
    let doc: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let map = |key: &str| -> BTreeMap<String, String> {
        doc.get(key)
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    };
    let (env, hide) = (map("env"), map("hide"));
    let code = runner::run(
        &args[at + 1..],
        &env,
        &hide,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    );
    std::process::exit(code);
}
