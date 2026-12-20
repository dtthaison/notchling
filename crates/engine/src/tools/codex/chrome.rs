pub const SERVER: &str = "notchling_chrome";
pub const COMMAND: &str = "npx";
pub const PACKAGE: &str = "chrome-devtools-mcp";
pub const VERSION: &str = "1.15.0";

pub fn package_spec() -> String {
    format!("{PACKAGE}@{VERSION}")
}

pub fn overrides() -> Vec<String> {
    vec![
        "-c".to_string(),
        format!("mcp_servers.{SERVER}.command=\"{COMMAND}\""),
        "-c".to_string(),
        format!("mcp_servers.{SERVER}.args=[\"-y\",\"{}\"]", package_spec()),
    ]
}

pub fn add_overrides(args: &mut Vec<String>) {
    let at = args.iter().position(|a| a == "--json").unwrap_or(1);
    for (i, item) in overrides().into_iter().enumerate() {
        args.insert(at + i, item);
    }
}

#[cfg(test)]
#[path = "chrome_tests.rs"]
mod tests;
