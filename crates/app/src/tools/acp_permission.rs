use std::collections::HashSet;

use notchling_engine::bridge::foreign::PermissionOption;
use notchling_engine::transcript::model::{DiffKind, DiffLine};
use serde_json::Value;

pub const PREVIEW_LINES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcpTool {
    Agy,
    Notchling,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AcpPermission {
    pub tool: AcpTool,
    pub rpc_id: String,
    pub title: String,
    pub tool_name: String,
    pub input: String,
    pub diff: Vec<DiffLine>,
    pub options: Vec<PermissionOption>,
}

fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

impl AcpPermission {
    pub fn from_prompt(p: &Value) -> Option<AcpPermission> {
        let tool = match p.get("tool").and_then(Value::as_str) {
            Some("agy") => AcpTool::Agy,
            Some("notchling") => AcpTool::Notchling,
            _ => return None,
        };
        let rpc_id = p.get("rpcId")?.as_str()?.to_owned();
        let options: Vec<PermissionOption> = p
            .get("options")?
            .as_array()?
            .iter()
            .filter_map(|o| {
                let id = o.get("id")?.as_str()?;
                Some(PermissionOption {
                    id: id.to_owned(),
                    name: o
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(id)
                        .to_owned(),
                    kind: text(o, "kind"),
                })
            })
            .collect();
        if options.is_empty() {
            return None;
        }
        let diff = p
            .get("diff")
            .and_then(Value::as_array)
            .map(|lines| {
                lines
                    .iter()
                    .map(|d| DiffLine {
                        kind: match d.get("kind").and_then(Value::as_str) {
                            Some("add") => DiffKind::Add,
                            Some("remove") => DiffKind::Remove,
                            Some("hunk") => DiffKind::Hunk,
                            _ => DiffKind::Context,
                        },
                        text: text(d, "text"),
                        number: None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let tool_name = text(p, "toolName");
        let summary = text(p, "summary");
        Some(AcpPermission {
            tool,
            rpc_id,
            title: if summary.is_empty() {
                tool_name.clone()
            } else {
                summary
            },
            tool_name,
            input: text(p, "input"),
            diff,
            options,
        })
    }

    pub fn ordered_options(&self) -> Vec<&PermissionOption> {
        let rank = |o: &PermissionOption| match o.kind.as_str() {
            "allow_once" => 0,
            "allow_always" => 1,
            "reject_once" => 3,
            "reject_always" => 4,
            _ if o.allows() => 2,
            _ => 5,
        };
        let mut indexed: Vec<(usize, &PermissionOption)> =
            self.options.iter().enumerate().collect();
        indexed.sort_by_key(|(i, o)| (rank(o), o.id != "allow_session", *i));
        indexed.into_iter().map(|(_, o)| o).collect()
    }

    pub fn preview(&self, max_lines: usize) -> Vec<(String, DiffKind)> {
        if !self.diff.is_empty() {
            return self
                .diff
                .iter()
                .take(max_lines)
                .map(|d| (d.text.clone(), d.kind))
                .collect();
        }
        let source = if self.input.is_empty() {
            &self.tool_name
        } else {
            &self.input
        };
        source
            .split('\n')
            .take(max_lines)
            .map(|l| (l.to_owned(), DiffKind::Context))
            .collect()
    }

    pub fn height(&self) -> f64 {
        let lines = self.preview(PREVIEW_LINES).len() as f64;
        28.0 + 20.0 + 18.0 + lines * 15.0 + 22.0 + self.options.len() as f64 * 36.0 + 28.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeldPrompt {
    pub prompt_id: String,
    pub session_id: String,
    pub permission: AcpPermission,
}

pub fn held_prompt(prompts: &[Value], row: &str, answered: &HashSet<String>) -> Option<HeldPrompt> {
    prompts.iter().find_map(|p| {
        let session_id = p.get("sessionId").and_then(Value::as_str)?;
        if session_id != row {
            return None;
        }
        let prompt_id = p.get("id")?.as_str()?;
        if answered.contains(prompt_id) {
            return None;
        }
        Some(HeldPrompt {
            prompt_id: prompt_id.to_owned(),
            session_id: session_id.to_owned(),
            permission: AcpPermission::from_prompt(p)?,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn prompt() -> Value {
        json!({
            "id": "agy-perm:agy:s1:1", "sessionId": "agy:s1", "tool": "agy", "kind": "permission",
            "toolName": "edit_file", "summary": "File hello.txt", "input": "hello.txt",
            "canAlwaysAllow": true, "rpcId": "1",
            "options": [
                {"id": "reject", "name": "Reject", "kind": "reject_once"},
                {"id": "always", "name": "Always allow", "kind": "allow_always"},
                {"id": "allow", "name": "Allow", "kind": "allow_once"},
                {"id": "never", "name": "Never", "kind": "reject_always"}
            ],
            "diff": [{"kind": "remove", "text": "hello"}, {"kind": "add", "text": "hello there"}]
        })
    }

    #[test]
    fn it_reads_the_daemons_prompt_and_orders_the_options() {
        let p = AcpPermission::from_prompt(&prompt()).unwrap();
        assert_eq!(
            (p.rpc_id.as_str(), p.title.as_str()),
            ("1", "File hello.txt")
        );
        assert_eq!(p.diff.len(), 2);
        assert_eq!(p.diff[1].kind, DiffKind::Add);
        let order: Vec<&str> = p.ordered_options().iter().map(|o| o.id.as_str()).collect();
        assert_eq!(order, ["allow", "always", "reject", "never"]);
        assert_eq!(
            p.preview(8),
            vec![
                ("hello".to_owned(), DiffKind::Remove),
                ("hello there".to_owned(), DiffKind::Add)
            ]
        );
        assert_eq!(
            p.height(),
            28.0 + 20.0 + 18.0 + 30.0 + 22.0 + 4.0 * 36.0 + 28.0
        );
    }

    fn notchling_prompt() -> Value {
        json!({
            "id": "notchling-perm:notchling:n1:4", "sessionId": "notchling:n1",
            "tool": "notchling", "kind": "permission", "toolName": "edit_file",
            "summary": "Edit a.txt", "title": "Edit a.txt", "input": "a.txt",
            "canAlwaysAllow": true, "rpcId": "4",
            "options": [
                {"id": "reject_once", "name": "Deny", "kind": "reject_once"},
                {"id": "allow_always", "name": "Always Allow", "kind": "allow_always"},
                {"id": "allow_session", "name": "Allow for Session", "kind": "allow_always"},
                {"id": "allow_once", "name": "Allow Once", "kind": "allow_once"}
            ],
            "diff": [{"kind": "remove", "text": "a"}, {"kind": "add", "text": "b"}]
        })
    }

    #[test]
    fn a_notchling_prompt_reads_as_one_and_maps_to_its_four_buttons() {
        let p = AcpPermission::from_prompt(&notchling_prompt()).unwrap();
        assert_eq!(p.tool, AcpTool::Notchling);
        assert_eq!(p.rpc_id, "4");
        let names: Vec<&str> = p
            .ordered_options()
            .iter()
            .map(|o| o.name.as_str())
            .collect();
        assert_eq!(
            names,
            ["Allow Once", "Allow for Session", "Always Allow", "Deny"]
        );
        assert_eq!(p.diff.len(), 2);
        assert_eq!(
            AcpPermission::from_prompt(&prompt()).unwrap().tool,
            AcpTool::Agy
        );
    }

    #[test]
    fn chat_holds_a_notchling_prompt_under_its_own_row() {
        let prompts = vec![notchling_prompt()];
        let none = HashSet::new();
        let held = held_prompt(&prompts, "notchling:n1", &none).expect("n1's prompt");
        assert_eq!(held.session_id, "notchling:n1");
        assert_eq!(held.permission.tool, AcpTool::Notchling);
        assert_eq!(held_prompt(&prompts, "agy:n1", &none), None);
        let hook = crate::notch::requests::HookRequest::from_prompt(&prompts[0]).unwrap();
        assert_eq!(hook.agy.map(|p| p.rpc_id), Some("4".to_owned()));
    }

    #[test]
    fn a_command_previews_its_input_and_other_prompts_are_not_antigravitys() {
        let mut p = prompt();
        p["diff"] = json!([]);
        p["input"] = json!("rm -rf build\nls");
        p["summary"] = json!("");
        let p = AcpPermission::from_prompt(&p).unwrap();
        assert_eq!(p.title, "edit_file", "no summary: the tool's name");
        assert_eq!(
            p.preview(1),
            vec![("rm -rf build".to_owned(), DiffKind::Context)]
        );
        let mut claude = prompt();
        claude["tool"] = json!("claude");
        assert_eq!(AcpPermission::from_prompt(&claude), None);
        let mut no_options = prompt();
        no_options["options"] = json!([]);
        assert_eq!(AcpPermission::from_prompt(&no_options), None);
    }

    #[test]
    fn a_held_prompt_carries_its_own_session_and_skips_answered_and_foreign_ones() {
        let mut other = prompt();
        other["id"] = json!("agy-perm:agy:s2:1");
        other["sessionId"] = json!("agy:s2");
        let mut claude = prompt();
        claude["id"] = json!("claude-prompt");
        claude["tool"] = json!("claude");
        let prompts = vec![claude, other, prompt()];
        let none = HashSet::new();
        let held = held_prompt(&prompts, "agy:s1", &none).expect("s1's prompt");
        assert_eq!(held.session_id, "agy:s1", "named by the prompt");
        assert_eq!(held.prompt_id, "agy-perm:agy:s1:1");
        assert_eq!(held.permission.rpc_id, "1");
        assert_eq!(
            held_prompt(&prompts, "agy:s2", &none).map(|h| h.session_id),
            Some("agy:s2".to_owned())
        );
        let answered: HashSet<String> = ["agy-perm:agy:s1:1".to_owned()].into();
        assert_eq!(held_prompt(&prompts, "agy:s1", &answered), None);
        assert_eq!(held_prompt(&prompts, "agy:s3", &none), None);
        assert_eq!(held_prompt(&[], "agy:s1", &none), None);
    }

    #[test]
    fn a_restarted_process_reusing_an_rpc_id_still_shows_its_prompt() {
        use notchling_engine::tools::acp::Permission;
        let asked = || {
            let params = json!({"toolCall": {"toolCallId": "t1", "title": "Run", "kind": "execute"},
                "options": [{"optionId": "yes", "name": "Allow", "kind": "allow_once"}]});
            let permission = Permission::parse(&json!(1), &params).unwrap();
            let mut card = permission.to_json();
            card["id"] = json!(format!("agy-perm:agy:s1:{}", permission.rpc_text()));
            card["sessionId"] = json!("agy:s1");
            card["tool"] = json!("agy");
            card
        };
        let (first, second) = (asked(), asked());
        let answered: HashSet<String> = [first["id"].as_str().unwrap().to_owned()].into();
        let held = held_prompt(std::slice::from_ref(&second), "agy:s1", &answered)
            .expect("the second card");
        assert_eq!(held.prompt_id, second["id"].as_str().unwrap());
    }
}
