use super::{
    answer, now_ms, retry_text, Event, Ran, Session, CANCELLED_BEFORE_RUN, CUT_CALL, NO_TOOLS,
};
use crate::permission::{Request, Verdict};
use crate::provider::textform::{coerce, schema_error};
use crate::provider::ToolCall;
use crate::sandbox_permissions::Access;
use crate::tools::bash::wants_network;
use crate::tools::ToolContext;
use crate::transcript::Line;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

impl Session<'_> {
    pub(super) fn tool_context(&self, cancel: &Arc<AtomicBool>) -> ToolContext {
        let mut ctx = ToolContext::new(self.cwd.clone(), cancel.clone());
        ctx.files = self.files.clone();
        ctx.todos = self.todos.clone();
        ctx.prompter = self.permissions.prompter();
        ctx.session = self.id.clone();
        ctx.images = self.input.images;
        ctx.skill_roots = self.input.skill_roots.clone();
        ctx.set_sandbox(&self.sandbox, self.permissions.mode(), self.spill_dir());
        ctx
    }

    pub(super) fn own_name(&self, called: &str) -> String {
        self.registry
            .get(called)
            .map_or_else(|| called.to_string(), |tool| tool.spec().name)
    }

    pub(super) fn run_tool(
        &mut self,
        call: &ToolCall,
        cut: bool,
        cancel: &Arc<AtomicBool>,
        on: &mut dyn FnMut(Event),
    ) -> Ran {
        let args = call.arguments();
        let shown = args.clone().unwrap_or(Value::Null);
        self.permissions.note_call(&call.id);
        on(Event::ToolUse {
            id: &call.id,
            name: &call.name,
            input: &shown,
        });
        if cut && !call.is_complete() {
            return Ran::bad(CUT_CALL.to_string());
        }
        if self.tools_off {
            return Ran::bad(NO_TOOLS.to_string());
        }
        let Some(tool) = self.registry.get(&call.name).filter(|_| {
            self.input
                .profile
                .allows(self.registry, &call.name, self.input.skills)
        }) else {
            return Ran::bad(format!("There is no tool named {}.", call.name));
        };
        let spec = tool.spec();
        let mut input = match args {
            Ok(v) => v,
            Err(m) => return Ran::bad(retry_text(&m, &spec.parameters)),
        };
        coerce(&mut input, &spec.parameters);
        if let Some(m) = schema_error(&input, &spec.parameters) {
            return Ran::bad(retry_text(&m, &spec.parameters));
        }
        if tool.class() == crate::tools::Class::WebFetch {
            return self.run_webfetch(&*tool, call, input, cancel, on);
        }
        let mut ctx = self.tool_context(cancel);
        let access = match ctx.prepare(tool.class(), &spec.name, &input) {
            Ok(access) => access,
            Err(error) => return Ran::failed(error),
        };
        let name = spec.name;
        let detail = self
            .masker
            .mask(&ctx.detail(&access, &*tool, &name, &input));
        let request = Request {
            class: tool.class(),
            tool: &name,
            detail: &detail,
            grant: ctx.grant(&*tool, &name, &input),
        };
        self.prepare_review(cancel);
        let spent = self.permissions.reviewer_spent();
        let call_id = call.id.clone();
        let masker = self.masker.clone();
        let model = self.permissions.reviewer_model();
        let (writer, failed) = (&self.writer, &mut self.transcript_failed);
        let networked = matches!(access, Access::Networked);
        let mut note = |detail: &str, state: &str, by: &str, reason: Option<&str>| {
            if state == crate::auto_review::BUSY {
                return answer::busy_note(writer.as_ref(), failed, on);
            }
            if state == "deny" && cancel.load(Ordering::SeqCst) {
                return;
            }
            if let Some(w) = writer.as_ref() {
                let line = Line::Permission {
                    call: call_id.clone(),
                    tool: name.clone(),
                    state: state.to_string(),
                    by: by.to_string(),
                    reason: reason.map(|r| masker.mask(r)),
                    model: (by == crate::auto_review::BY)
                        .then(|| model.clone())
                        .flatten(),
                    detail: (by == crate::auto_review::BY || networked)
                        .then(|| crate::auto_review::call_detail(detail)),
                };
                if w.append(now_ms(), line).is_err() {
                    *failed = true;
                }
            }
            if let ("waiting", crate::ask_card::BY_CARD, Some(id)) = (state, by, reason) {
                on(Event::Note {
                    kind: crate::ask_card::CARD_NOTE,
                    text: id,
                });
            }
        };
        let swapped = (networked || matches!(access, Access::Shell { sandboxed: false }))
            .then(|| {
                let command = crate::tools::text_of(&input, "command").unwrap_or_default();
                let shown = self.masker.mask(&crate::display::command(command));
                self.permissions
                    .try_sandbox(&request, &input, &masker, &mut |state, by, reason| {
                        note(&shown, state, by, reason)
                    })
            })
            .flatten();
        let verdict = match &swapped {
            Some(_) => Some(Verdict::Run),
            None => (!cancel.load(Ordering::SeqCst)).then(|| {
                self.permissions.decide_access(
                    &request,
                    &access,
                    &input,
                    &masker,
                    &mut |state, by, reason| note(&detail, state, by, reason),
                )
            }),
        };
        self.note_spent(spent);
        let Some(verdict) = verdict.filter(|_| !cancel.load(Ordering::SeqCst)) else {
            return Ran::failed(CANCELLED_BEFORE_RUN.to_string());
        };
        if let Verdict::Refused(reason) = verdict {
            return Ran {
                content: reason.clone(),
                picture: None,
                error: true,
                ms: 0,
                denial: Some(reason),
                bad: false,
                read: None,
            };
        }
        let tried_first = swapped.is_some();
        let sandboxed = tried_first || access.sandboxed();
        let told = if networked {
            crate::auto_review::OFFLINE_NOTE
        } else if swapped.as_ref().is_some_and(wants_network) {
            crate::auto_review::NETWORK_NOTE
        } else {
            crate::auto_review::SANDBOXED_NOTE
        };
        if let Some(swapped) = swapped {
            input = swapped;
        }
        let networked = (networked || tried_first) && wants_network(&input);
        let started = Instant::now();
        let mut result = tool.run(&input, &ctx);
        if tried_first {
            result.content.push('\n');
            result.content.push_str(told);
        }
        if tool.class() == crate::tools::Class::Edit && !result.is_error {
            if let Some(file) = &ctx.file_access {
                self.permissions.wrote(&file.path);
            }
        }
        if tool.class() == crate::tools::Class::Shell {
            if let Some(command) = crate::tools::text_of(&input, "command") {
                self.permissions.wrote_by(command);
                if !networked {
                    self.permissions.ran(command);
                }
                if sandboxed {
                    self.permissions.ran_sandboxed(command);
                }
            }
        }
        Ran {
            content: result.content,
            picture: result.picture,
            error: result.is_error,
            ms: started.elapsed().as_millis() as u64,
            denial: None,
            bad: false,
            read: result.read,
        }
    }
}
