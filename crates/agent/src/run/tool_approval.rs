use super::answer::busy_note;
use super::{now_ms, Event, Ran, Session};
use crate::net_guard::Target;
use crate::permission::{Approval, Request, Verdict};
use crate::provider::ToolCall;
use crate::sandbox_permissions::Access;
use crate::tools::{text_of, Tool, ToolContext};
use crate::transcript::Line;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

impl Session<'_> {
    pub(super) fn run_webfetch(
        &mut self,
        tool: &dyn Tool,
        call: &ToolCall,
        mut input: Value,
        cancel: &Arc<AtomicBool>,
        on: &mut dyn FnMut(Event),
    ) -> Ran {
        let target = match Target::parse(text_of(&input, "url").unwrap_or_default()) {
            Ok(target) => target,
            Err(error) => return Ran::failed(error),
        };
        input["url"] = Value::String(target.url().as_str().into());
        let ctx = ToolContext::new(self.cwd.clone(), Arc::clone(cancel));
        self.prepare_review(cancel);
        let spent = self.permissions.reviewer_spent();
        let model = self.permissions.reviewer_model();
        let mut denial = None;
        let mut approve = |input: &Value| {
            let detail = self.masker.mask(&tool.detail(input));
            let request = Request {
                class: tool.class(),
                tool: "WebFetch",
                detail: &detail,
                grant: tool.grant(input),
            };
            let mut approval = Approval::Standard;
            let verdict = self.permissions.decide_access(
                &request,
                &Access::Standard,
                input,
                &self.masker,
                &mut |state, by, reason| {
                    if state == crate::auto_review::BUSY {
                        return busy_note(self.writer.as_ref(), &mut self.transcript_failed, on);
                    }
                    if state == "deny" && cancel.load(Ordering::SeqCst) {
                        return;
                    }
                    if Approval::from_decision(state, by, reason) == Approval::Rule {
                        approval = Approval::Rule;
                    }
                    if let Some(writer) = self.writer.as_ref() {
                        let line = Line::Permission {
                            call: call.id.clone(),
                            tool: request.tool.into(),
                            state: state.into(),
                            by: by.into(),
                            reason: reason.map(|r| self.masker.mask(r)),
                            model: (by == crate::auto_review::BY)
                                .then(|| model.clone())
                                .flatten(),
                            detail: (by == crate::auto_review::BY)
                                .then(|| crate::auto_review::call_detail(&detail)),
                        };
                        if writer.append(now_ms(), line).is_err() {
                            self.transcript_failed = true;
                        }
                    }
                },
            );
            match verdict {
                Verdict::Run => Ok(approval),
                Verdict::Refused(reason) => {
                    denial = (!cancel.load(Ordering::SeqCst)).then(|| reason.clone());
                    Err(reason)
                }
            }
        };
        let approved = approve(&input);
        if cancel.load(Ordering::SeqCst) {
            self.note_spent(spent);
            return Ran::failed(super::CANCELLED_BEFORE_RUN.to_string());
        }
        let approval = match approved {
            Ok(approval) => approval,
            Err(reason) => {
                self.note_spent(spent);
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
        };
        let started = Instant::now();
        let result = tool.run_with_approval(&input, &ctx, approval, &mut approve);
        self.note_spent(spent);
        if !result.is_error {
            self.permissions
                .fetched(text_of(&input, "url").unwrap_or_default());
        }
        Ran {
            content: result.content,
            picture: None,
            error: result.is_error,
            ms: started.elapsed().as_millis() as u64,
            denial,
            bad: false,
            read: result.read,
        }
    }
}
