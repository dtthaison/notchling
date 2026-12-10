use std::path::PathBuf;
use std::sync::Arc;

use notchling_engine::bots::personal::brain::{Choice, Hold};
use notchling_engine::catalog::Tool as CatalogTool;
use notchling_engine::delegate::claude_account;
use notchling_engine::delegate::options::Tool;
use serde_json::Value;

use crate::bots_personal_brain::{choices_of, hold_of, process_run, DelegateBrain, Run};
use crate::bots_personal_ops::PersonalOps;
use crate::daemon_wiring::Wired;
use crate::layout::Layout;

pub fn tool_of(name: &str) -> Option<Tool> {
    match name {
        "claude" => Some(Tool::Claude),
        "agy" => Some(Tool::Agy),
        "codex" => Some(Tool::Codex),
        _ => None,
    }
}

pub fn catalog_tool(name: &str) -> Option<CatalogTool> {
    match name {
        "claude" => Some(CatalogTool::Claude),
        "agy" => Some(CatalogTool::Antigravity),
        "codex" => Some(CatalogTool::Codex),
        _ => None,
    }
}

pub fn pool_args(role: &str) -> Vec<String> {
    vec![
        "delegate-models".into(),
        "--for".into(),
        role.into(),
        "--json".into(),
    ]
}

pub fn pool_from(
    run: &Run,
    role: &str,
    claude: &[String],
    window: &dyn Fn(&str, &str) -> Option<u64>,
) -> Vec<Choice> {
    let Ok(out) = run(&pool_args(role)) else {
        return Vec::new();
    };
    let picks: Value = serde_json::from_str(out.trim()).unwrap_or(Value::Null);
    choices_of(&picks, claude, window)
}

pub fn bind_brain(personal: &Arc<PersonalOps>, layout: &Layout, wired: &Wired) {
    let Ok(exe) = std::env::current_exe().and_then(std::fs::canonicalize) else {
        return;
    };
    let run = process_run(exe);
    personal.bind_spawner(Arc::new(DelegateBrain::new(run.clone())));
    let settings: PathBuf = layout.data_dir.join("settings.json");
    let catalog = wired.catalog.clone();
    let limits = wired.limits.clone();
    let holds_wired = HoldSource { limits };
    personal.bind_pool(Arc::new(move |role: &str, now_ms: i64| {
        let claude = claude_account::enabled(Some(&settings));
        let window = |tool: &str, model: &str| {
            catalog_tool(tool).and_then(|t| catalog.context_window(t, model))
        };
        let choices = pool_from(&run, role, &claude, &window);
        (choices, holds_wired.holds(now_ms as f64 / 1000.0))
    }));
}

struct HoldSource {
    limits: Arc<crate::limits_ops::LimitsOps>,
}

impl HoldSource {
    fn holds(&self, now_secs: f64) -> Vec<Hold> {
        let mut holds: Vec<Hold> = self
            .limits
            .claude_hits(now_secs)
            .into_iter()
            .map(|e| {
                hold_of(
                    "claude",
                    &e.account,
                    e.quota.model.as_deref(),
                    e.quota.expires_at,
                )
            })
            .collect();
        for (name, tool) in [("agy", Tool::Agy), ("codex", Tool::Codex)] {
            holds.extend(
                self.limits
                    .delegate_hits(tool, now_secs)
                    .into_iter()
                    .map(|e| {
                        hold_of(
                            name,
                            &e.account,
                            e.quota.model.as_deref(),
                            e.quota.expires_at,
                        )
                    }),
            );
        }
        holds
    }
}
