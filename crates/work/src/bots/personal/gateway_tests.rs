use super::gateway::*;
use super::home_tests::temp_dir;
use serde_json::{json, Value};
use std::cell::RefCell;

struct Fake {
    granted: Vec<String>,
    calls: RefCell<Vec<(String, String, Value)>>,
}

impl Upstream for Fake {
    fn tools(&self) -> Result<Vec<Value>, String> {
        Ok(tools_for(&self.granted))
    }
    fn call(&self, connector: &str, tool: &str, arguments: &Value) -> Result<Value, String> {
        self.calls
            .borrow_mut()
            .push((connector.into(), tool.into(), arguments.clone()));
        if tool == "API-get-self" {
            return Err("secret_no_rule".into());
        }
        Ok(json!({"content": [{"type": "text", "text": "[secret:notion-token]"}]}))
    }
}

fn fake(granted: &[&str]) -> Fake {
    Fake {
        granted: granted.iter().map(|g| g.to_string()).collect(),
        calls: RefCell::new(Vec::new()),
    }
}

fn ask(up: &Fake, line: Value) -> Value {
    serde_json::from_str(&reply(&line.to_string(), up).expect("a reply")).expect("json")
}

#[test]
fn initialize_and_notifications() {
    let up = fake(&[]);
    let init = ask(
        &up,
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}),
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init["result"]["serverInfo"]["name"], SERVER);
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert!(reply(&note.to_string(), &up).is_none());
    let unknown = ask(
        &up,
        json!({"jsonrpc": "2.0", "id": 2, "method": "resources/list"}),
    );
    assert_eq!(unknown["error"]["code"], -32601);
    assert!(reply("not json", &up).is_some());
}

#[test]
fn lists_only_granted_read_tools() {
    let up = fake(&["notion", "gmail.read_email"]);
    let list = ask(
        &up,
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}),
    );
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"notion__API-post-search"));
    assert!(names.contains(&"gmail__read_email"));
    assert!(!names.contains(&"gmail__search_emails"));
    assert!(tools_for(&[]).is_empty());
}

#[test]
fn calls_go_upstream_and_refusals_are_tool_errors() {
    let up = fake(&["notion"]);
    let ok = ask(
        &up,
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "notion__API-post-search", "arguments": {"query": "plans"}}}),
    );
    assert_eq!(ok["result"]["content"][0]["text"], "[secret:notion-token]");
    assert_eq!(
        up.calls.borrow()[0],
        (
            "notion".into(),
            "API-post-search".into(),
            json!({"query": "plans"})
        )
    );
    let no = ask(
        &up,
        json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "notion__API-get-self"}}),
    );
    assert_eq!(no["result"]["isError"], true);
    assert!(no["result"]["content"][0]["text"]
        .as_str()
        .is_some_and(|t| t.contains("secret_no_rule")));
    let stranger = ask(
        &up,
        json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "slack__post"}}),
    );
    assert_eq!(stranger["result"]["isError"], true);
    assert_eq!(up.calls.borrow().len(), 2);
    assert_eq!(split_name("notion__"), None);
}

#[test]
fn config_names_only_the_gateway_and_no_secret() {
    let data = temp_dir();
    let home = data.join("assistant");
    assert!(write_mcp(&home, "/Applications/Notchling.app/notchling").expect("write"));
    assert!(!write_mcp(&home, "/Applications/Notchling.app/notchling").expect("again"));
    let text = std::fs::read_to_string(home.join(MCP_FILE)).expect("mcp");
    let config: Value = serde_json::from_str(&text).expect("json");
    let servers = config["mcpServers"].as_object().expect("servers");
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[SERVER]["args"], json!(["bot", "gateway"]));
    assert!(servers[SERVER].get("env").is_none());
    let settings: Value =
        serde_json::from_str(&std::fs::read_to_string(home.join(SETTINGS_FILE)).expect("s"))
            .expect("json");
    assert_eq!(settings["enabledMcpjsonServers"], json!([SERVER]));
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn a_bots_settings_can_not_switch_its_hook_off() {
    let hook = Some("'/x/notchling' hook --bot-fetch personal/assistant");
    let read = |text: Option<String>| -> Value {
        serde_json::from_str(&text.expect("settings")).expect("json")
    };
    for off in ["true", "\"yes\"", "false"] {
        let mine = format!(r#"{{"disableAllHooks": {off}, "model": "m"}}"#);
        let on = read(settings_with(Some(&mine), hook));
        assert_eq!(on["disableAllHooks"], false, "{off}");
        assert_eq!(on["model"], "m");
    }
    assert_eq!(read(settings_with(None, hook))["disableAllHooks"], false);
    let left = read(settings_with(settings_with(None, hook).as_deref(), None));
    assert_eq!(left, json!({}));
}

#[test]
fn a_bot_can_not_open_its_marked_texts_as_files() {
    let hook = Some("'/x/notchling' hook --bot-fetch personal/assistant");
    let read = |text: Option<String>| -> Value {
        serde_json::from_str(&text.expect("settings")).expect("json")
    };
    let kept = json!(["Read(./media/**)", "Read(./memory/**)"]);
    let first = settings_with(None, hook);
    assert_eq!(read(first.clone())["permissions"]["deny"], kept);
    assert_eq!(settings_with(first.as_deref(), hook), first);
    assert_eq!(read(settings_with(first.as_deref(), None)), json!({}));
    let mine = r#"{"permissions": {"allow": ["Read"], "deny": ["Read(./work/**)"]}}"#;
    let on = settings_with(Some(mine), hook);
    let deny = read(on.clone())["permissions"]["deny"].clone();
    assert_eq!(deny.as_array().map(Vec::len), Some(3));
    assert_eq!(deny[0], "Read(./work/**)");
    let off = read(settings_with(on.as_deref(), None));
    let before: Value = serde_json::from_str(mine).expect("json");
    assert_eq!(off, before);
    let earlier = r#"{"permissions": {"deny": ["Read(./memory/episodes/**)",
        "Read(./memory/threads/**)", "Read(./memory/recall/**)"]}}"#;
    assert_eq!(read(settings_with(Some(earlier), hook)), read(first));
    assert_eq!(read(settings_with(Some(earlier), None)), json!({}));
    for odd in [
        r#"{"permissions": []}"#,
        r#"{"permissions": {"deny": "x"}}"#,
    ] {
        assert_eq!(settings_with(Some(odd), hook), None, "{odd}");
    }
}

#[test]
fn a_homes_local_settings_can_not_switch_the_hook_off_either() {
    let data = temp_dir();
    let home = data.join("assistant");
    let local = home.join(".claude").join("settings.local.json");
    let exe = "/Applications/Notchling.app/notchling";
    write_mcp(&home, exe).expect("write");
    assert!(!local.exists());
    std::fs::write(&local, r#"{"disableAllHooks": true, "model": "m"}"#).expect("local");
    assert!(write_mcp(&home, exe).expect("again"));
    let text = std::fs::read_to_string(&local).expect("local");
    let now: Value = serde_json::from_str(&text).expect("json");
    assert_eq!(now, json!({"disableAllHooks": false, "model": "m"}));
    assert!(!write_mcp(&home, exe).expect("once"));
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn the_gateway_touches_only_its_own_key_in_the_homes_settings() {
    let data = temp_dir();
    let home = data.join("assistant");
    std::fs::create_dir_all(home.join(".claude")).expect("dir");
    let mine = r#"{"permissions": {"allow": ["Read"]}, "enabledMcpjsonServers": ["other"],
        "hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "mine"}]}]}}"#;
    std::fs::write(home.join(SETTINGS_FILE), mine).expect("write");
    write_mcp(&home, "/Applications/Notchling.app/notchling").expect("write");
    let read = || -> Value {
        serde_json::from_str(&std::fs::read_to_string(home.join(SETTINGS_FILE)).expect("s"))
            .expect("json")
    };
    let on = read();
    assert_eq!(on["permissions"]["allow"], json!(["Read"]));
    assert_eq!(on["enabledMcpjsonServers"], json!(["other", SERVER]));
    let pre = on["hooks"]["PreToolUse"].as_array().expect("pre");
    assert_eq!(pre.len(), 2);
    assert_eq!(pre[0]["hooks"][0]["command"], "mine");
    assert_eq!(pre[1]["matcher"], "WebFetch|WebSearch");
    let name = data.file_name().and_then(|n| n.to_str()).expect("name");
    assert_eq!(
        pre[1]["hooks"][0]["command"],
        format!("'/Applications/Notchling.app/notchling' hook --bot-fetch {name}/assistant")
    );
    write_mcp(&home, "/Applications/Notchling.app/notchling").expect("again");
    assert_eq!(
        read()["hooks"]["PreToolUse"].as_array().map(Vec::len),
        Some(2)
    );
    remove_mcp(&home);
    assert!(!home.join(MCP_FILE).exists());
    let off = read();
    assert_eq!(off["permissions"]["allow"], json!(["Read"]));
    assert_eq!(off["enabledMcpjsonServers"], json!(["other"]));
    assert_eq!(
        off["hooks"],
        json!({"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "mine"}]}]})
    );
    std::fs::write(home.join(SETTINGS_FILE), "not json").expect("write");
    assert!(write_mcp(&home, "/x/notchling").is_err());
    assert_eq!(
        std::fs::read_to_string(home.join(SETTINGS_FILE)).expect("s"),
        "not json"
    );
    let _ = std::fs::remove_dir_all(&data);
}
