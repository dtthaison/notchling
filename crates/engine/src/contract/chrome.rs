use serde_json::{json, Value};

use super::Tool;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Apply {
    Restart,
    NextTurn,
}

impl Apply {
    pub const fn word(self) -> &'static str {
        match self {
            Apply::Restart => "restart",
            Apply::NextTurn => "next_turn",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Adapter {
    pub tool: Tool,
    pub setting: Option<&'static str>,
    pub apply: Apply,
    pub next_turn_op: Option<&'static str>,
    pub how: &'static str,
}

impl Adapter {
    pub const fn supported(self) -> bool {
        self.setting.is_some()
    }
}

pub fn adapters() -> [Adapter; 4] {
    [
        super::claude::chrome::adapter(),
        super::codex::chrome::adapter(),
        super::antigravity::chrome::adapter(),
        super::notchling::chrome::adapter(),
    ]
}

pub fn adapter(tool: Tool) -> Option<Adapter> {
    adapters().into_iter().find(|a| a.tool == tool)
}

pub fn status(read_bool: &dyn Fn(&str) -> Option<bool>) -> Value {
    let tools: Vec<Value> = adapters()
        .into_iter()
        .map(|a| {
            let on = a.setting.map(|key| read_bool(key).unwrap_or(false));
            json!({
                "tool": a.tool.name(),
                "title": a.tool.title(),
                "supported": a.supported(),
                "on": on,
                "setting": a.setting,
                "applies": a.apply.word(),
                "how": a.how,
            })
        })
        .collect();
    json!({ "tools": tools })
}

#[cfg(test)]
#[path = "chrome_tests.rs"]
mod tests;
