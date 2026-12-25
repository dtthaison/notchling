use super::{now_ms, Session};
use crate::permission::{Request, Verdict};
use crate::tools::spill::cap;
use crate::transcript::{Block, Line};
use serde_json::json;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub(super) const SHELL_OUTPUT: &str = "Output of that shell command (the user ran it, not you):";
pub struct ShellRun {
    pub text: String,
    pub error: bool,
    pub refused: bool,
}

impl ShellRun {
    fn refused(text: &str) -> ShellRun {
        ShellRun {
            text: text.to_string(),
            error: true,
            refused: true,
        }
    }
}

impl Session<'_> {
    pub fn run_shell(&mut self, command: &str, cancel: &Arc<AtomicBool>) -> ShellRun {
        let command = command.trim();
        if command.is_empty() {
            return ShellRun::refused("Type a command after !.");
        }
        let registry = self.registry;
        let Some(tool) = registry.get("Bash").filter(|_| {
            self.input
                .profile
                .allows(registry, "Bash", self.input.skills)
        }) else {
            return ShellRun::refused("Bash isn't available here.");
        };
        let input = json!({
            "command": command,
            "timeout": null,
            "description": null,
            "unsandboxed": false,
        });
        let mut ctx = self.tool_context(cancel);
        let access = match ctx.prepare(tool.class(), "Bash", &input) {
            Ok(access) => access,
            Err(error) => return ShellRun::refused(&error),
        };
        self.shells += 1;
        let id = format!("s{}", self.shells);
        let detail = self
            .masker
            .mask(&ctx.detail(&access, &*tool, "Bash", &input));
        let request = Request {
            class: tool.class(),
            tool: "Bash",
            detail: &detail,
            grant: ctx.grant(&*tool, "Bash", &input),
        };
        let masker = self.masker.clone();
        let (writer, failed) = (&self.writer, &mut self.transcript_failed);
        let mut note = |state: &str, by: &str, reason: Option<&str>| {
            if let Some(w) = writer.as_ref() {
                let line = Line::Permission {
                    call: id.clone(),
                    tool: "Bash".to_string(),
                    state: state.to_string(),
                    by: by.to_string(),
                    reason: reason.map(|r| masker.mask(r)),
                    model: None,
                    detail: None,
                };
                if w.append(now_ms(), line).is_err() {
                    *failed = true;
                }
            }
        };
        let verdict = self
            .permissions
            .decide_typed(&request, &access, &input, &masker, &mut note);
        if let Verdict::Refused(reason) = verdict {
            return ShellRun {
                text: reason,
                error: true,
                refused: true,
            };
        }
        let result = tool.run(&input, &ctx);
        let masked = self.masker.mask(&result.content);
        self.permissions.observe_from("", &masked);
        let content = match cap(
            &masked,
            &format!("shell-{}", self.shells),
            &self.spill_dir(),
        ) {
            Some(capped) => capped.text,
            None => masked,
        };
        let text = self.masker.mask(&format!("!{command}"));
        let attachments = vec![Block::Text {
            text: format!("{SHELL_OUTPUT}\n{content}"),
        }];
        let message = Self::user_message(&text, &attachments);
        self.log(Line::User {
            id: id.clone(),
            text,
            attachments,
            source: self.config.source.clone(),
            outbox: None,
        });
        self.history
            .push(message, Some(id), self.turn.saturating_add(1));
        ShellRun {
            text: content,
            error: result.is_error,
            refused: false,
        }
    }
}
