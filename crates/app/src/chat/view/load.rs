use super::*;
use crate::chat::branches_state::selection_moved;
use crate::chat::sidebar::{is_claude_job, is_unstarted_draft, PendingTarget};
use crate::tools::requests::{is_draft, NOTCHLING_DRAFT_PREFIX};
use notchling_engine::search::SessionTool;
use notchling_engine::sessions::{Agent, AgentGroup};
use notchling_locale as t;

pub(super) struct PendingAgent {
    pub(super) draft: String,
    pub(super) pending: PendingSession,
    pub(super) row: String,
    pub(super) adopt: bool,
}

fn row_of(target: &PendingTarget) -> String {
    let target = match target {
        PendingTarget::ClaudeJob(job) => return job.clone(),
        PendingTarget::Session(target) => target,
    };
    let prefix = match target.tool {
        SessionTool::Codex => crate::tools::requests::CODEX_PREFIX,
        SessionTool::Antigravity => crate::tools::requests::AGY_PREFIX,
        SessionTool::Notchling => crate::tools::requests::NOTCHLING_PREFIX,
        SessionTool::Claude => "",
    };
    format!("{prefix}{}", target.session_id)
}

fn ref_of(row: &str) -> Option<SessionRef> {
    let (tool, prefix) = [
        (SessionTool::Codex, crate::tools::requests::CODEX_PREFIX),
        (SessionTool::Antigravity, crate::tools::requests::AGY_PREFIX),
        (
            SessionTool::Notchling,
            crate::tools::requests::NOTCHLING_PREFIX,
        ),
    ]
    .into_iter()
    .find(|(_, prefix)| row.starts_with(prefix))?;
    Some(SessionRef {
        tool,
        session_id: row[prefix.len()..].to_owned(),
    })
}

pub(super) fn place(all: &mut Vec<Session>, draft: Session) {
    let key = |s: &Session| (s.agent.group, std::cmp::Reverse(s.agent.since_ms));
    let at = match draft.agent.group {
        AgentGroup::Working => all.iter().position(|s| key(s) > key(&draft)),
        _ => None,
    };
    all.insert(at.unwrap_or(all.len()), draft);
}

impl ChatView {
    pub(super) fn on_draft(&mut self, draft: &str, change: impl Fn(&mut Agent)) {
        let rows = self.new_drafts.iter_mut().chain(self.sessions.iter_mut());
        for row in rows.filter(|s| s.agent.id == draft) {
            change(&mut row.agent);
        }
    }

    pub(super) fn draft_over(&mut self, draft: &str) {
        self.tools.first.remove(draft);
        self.tools.stop_named.remove(draft);
        self.tools.stopping.take_if(|(row, _)| row == draft);
        self.on_draft(draft, |agent| {
            agent.group = AgentGroup::Completed;
            agent.label = t::chat::sheet_draft_label().to_owned();
        });
    }

    pub(super) fn track_agent_draft(&mut self, draft: &str, target: PendingTarget) {
        let row = row_of(&target);
        self.pending_agents.push(PendingAgent {
            draft: draft.to_owned(),
            pending: PendingSession::for_target(target, now_ms()),
            row,
            adopt: false,
        });
    }

    pub(super) fn follow_draft_row(&mut self, draft: &str, row: &str, cx: &mut Context<Self>) {
        if self.pending_agents.iter().any(|p| p.draft == draft) {
            return;
        }
        let Some(target) = ref_of(row) else {
            self.new_drafts.retain(|d| d.agent.id != draft);
            self.rekey_draft(draft, row, cx);
            self.mark_used(row);
            if self.selected.as_deref() == Some(draft) {
                self.selected = Some(row.to_owned());
                self.loading = true;
                self.show_draft(cx);
                self.refresh_slash_commands(row, cx);
            }
            return;
        };
        self.pending_agents.push(PendingAgent {
            draft: draft.to_owned(),
            pending: PendingSession::new(target, now_ms()),
            row: row.to_owned(),
            adopt: true,
        });
        self.stop_now_named(draft, row, cx);
        self.wake_pending_drafts(PendingSession::WAIT_MS, cx);
    }

    pub(super) fn wake_pending_drafts(&self, wait_ms: i64, cx: &mut Context<Self>) {
        let wake = std::time::Duration::from_millis(wait_ms as u64 + 200);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wake).await;
            this.update(cx, |view, cx| {
                if !view.pending_agents.is_empty() {
                    view.reload_now(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn pending_row(&self, id: &str) -> Option<String> {
        self.pending_agents
            .iter()
            .find(|p| p.draft == id && !p.row.is_empty())
            .map(|p| p.row.clone())
    }

    pub(super) fn pending_action_id(&self, id: &str) -> Option<String> {
        let pending = self.pending_agents.iter().find(|p| p.draft == id)?;
        if let PendingTarget::ClaudeJob(job) = &pending.pending.target {
            if let Some(agent) = self
                .source
                .view()
                .agents
                .into_iter()
                .flatten()
                .find(|a| a.id != *job && is_claude_job(a, job))
            {
                return Some(agent.id);
            }
        }
        Some(pending.row.clone())
    }

    fn settle_agent_drafts(
        &mut self,
        all: &mut Vec<Session>,
        cx: &mut Context<Self>,
    ) -> Option<(String, Option<String>)> {
        let mut settled = Vec::new();
        let mut over = Vec::new();
        let mut agents = std::mem::take(&mut self.pending_agents);
        let now = now_ms();
        agents.retain(|agent| {
            let state = agent.pending.after_timed(all, now);
            if let PendingTarget::ClaudeJob(job) = &agent.pending.target {
                if let Some(index) = all
                    .iter()
                    .position(|s| s.agent.id == *job && is_claude_job(&s.agent, job))
                {
                    let provisional = all.remove(index);
                    if let Some(draft) = self
                        .new_drafts
                        .iter_mut()
                        .find(|d| d.agent.id == agent.draft)
                    {
                        draft.agent.group = provisional.agent.group;
                        draft.agent.at_prompt = provisional.agent.at_prompt;
                    }
                }
            }
            match state {
                Pending::Found(id) => {
                    settled.push((agent.draft.clone(), Some(id)));
                    false
                }
                Pending::Waiting => true,
                Pending::GaveUp
                    if (self.tools.live.is_working(&agent.row)
                        || self.tools.first.contains_key(&agent.draft)
                        || self.selected.as_deref() == Some(agent.draft.as_str())
                        || self.holds_text(&agent.draft))
                        && !self.source.was_deleted(&agent.row) =>
                {
                    let runs = self.tools.live.is_working(&agent.row)
                        || self.tools.first.contains_key(&agent.draft);
                    if agent.adopt && !runs {
                        over.push(agent.draft.clone());
                    }
                    true
                }
                Pending::GaveUp => {
                    let adopted = agent.adopt.then(|| agent.row.clone());
                    settled.push((agent.draft.clone(), adopted));
                    false
                }
            }
        });
        self.pending_agents = agents;
        for draft in &over {
            self.draft_over(draft);
        }
        let mut select = None;
        for (draft, real) in settled {
            self.new_drafts.retain(|d| d.agent.id != draft);
            if let Some(id) = &real {
                self.reopen_row(id, all);
                self.rekey_draft(&draft, id, cx);
                self.mark_used(id);
            }
            if self.selected.as_deref() == Some(draft.as_str()) {
                select = Some((draft, real));
            }
        }
        select
    }

    pub fn show_session(
        &mut self,
        target: SessionRef,
        child: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.pending_child = child.as_deref().map(PendingChild::new);
        let found = row_for(&self.sessions, &target);
        self.show_or_wait(found, PendingSession::new(target, now_ms()), cx);
    }

    pub(super) fn show_resumed_job(&mut self, job: &str, cx: &mut Context<Self>) {
        let now = now_ms();
        let mut pending = PendingSession::for_target(PendingTarget::ClaudeJob(job.to_owned()), now);
        let found = match pending.after_load(&self.sessions, now) {
            Pending::Found(id) => Some(id),
            Pending::Waiting | Pending::GaveUp => None,
        };
        self.show_or_wait(found, pending, cx);
    }

    fn show_or_wait(
        &mut self,
        found: Option<String>,
        pending: PendingSession,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = found {
            self.pending_session = None;
            self.select(&id, cx);
        } else {
            self.pending_session = Some(pending);
            self.gate.changed();
            cx.notify();
        }
    }

    pub(super) fn start_load(&mut self, cx: &mut Context<Self>) {
        self.gate.reloaded(now_ms());
        self.refresh_past(cx);
        let Some(mut loader) = self.loader.take() else {
            self.load_again = true;
            return;
        };
        let asked = self.selected.clone();
        let wanted = self.loader_id(asked.as_deref());
        let view = self.source.view();
        let (shells, codex) = (view.shells, view.remote_codex);
        let claude = view.agents.map(|mut agents| {
            agents.extend(shells);
            agents.extend(codex);
            agents
        });
        let live = view.tools;
        loader.others = view.others;
        loader.files_prompts = view.prompts.is_none();
        loader.more_subagents = std::mem::take(&mut self.more_subagents);
        loader.open_groups = self.open_groups.clone();
        loader.more_under = std::mem::take(&mut self.more_under);
        loader.past = self.past.sessions();
        loader.open = self
            .selected_session()
            .filter(|s| self.stays_open(s))
            .cloned();
        loader.machines = crate::chat::delegated::Machines::of(&self.cluster.snapshot());
        loader.subagent_path = self.open_subagent.as_ref().map(|o| o.agent.path.clone());
        loader.subagent_origin = self
            .open_subagent
            .as_ref()
            .map_or_else(Default::default, |o| o.agent.origin);
        cx.spawn(async move |this, cx| {
            let (loader, loaded) = cx
                .background_executor()
                .spawn(async move {
                    let loaded = loader.load_live(wanted.as_deref(), claude, &live, now_ms());
                    (loader, loaded)
                })
                .await;
            this.update(cx, |view, cx| view.apply(asked, loader, loaded, cx))
                .ok();
        })
        .detach();
    }

    pub(super) fn apply(
        &mut self,
        asked: Option<String>,
        mut loader: Loader,
        loaded: Loaded,
        cx: &mut Context<Self>,
    ) {
        let stale = std::mem::take(&mut loader.past);
        self.loader = Some(loader);
        self.now_ms = loaded.now_ms;
        self.take_live();
        let mut all =
            crate::chat::sidebar_completed::with_past(loaded.sessions, &stale, &self.past);
        self.delegated = loaded.delegated;
        self.tools.held = loaded.held;
        self.pruned = loaded.pruned;
        self.job_parents = loaded.job_parents;
        self.folders_gone = loaded.folders_gone;
        let (selected, starting) = (self.selected.clone(), &self.tools.starting);
        let waiting: Vec<_> = self
            .pending_agents
            .iter()
            .map(|p| p.draft.clone())
            .collect();
        self.new_drafts.retain(|d| {
            if waiting.contains(&d.agent.id) || is_unstarted_draft(&d.agent.id) {
                return true;
            }
            if d.agent.id.starts_with(NOTCHLING_DRAFT_PREFIX) {
                return false;
            }
            selected.as_deref() == Some(d.agent.id.as_str()) || starting.contains_key(&d.agent.id)
        });
        let mut draft_asked = asked
            .as_deref()
            .is_some_and(|id| self.new_drafts.iter().any(|d| d.agent.id == id));
        self.prompt.files = loaded.requests;
        let mut asked = asked;
        let settled = self.settle_agent_drafts(&mut all, cx);
        for draft in self.new_drafts.iter().cloned() {
            place(&mut all, draft);
        }
        self.hold_first_turns(&mut all);
        if let Some((draft, real)) = settled {
            match real {
                Some(id) => {
                    self.sessions = self.open_rows(all);
                    self.push_past();
                    self.follow(&id, cx);
                    return;
                }
                None => {
                    if asked.as_deref() != Some(draft.as_str()) {
                        asked = self.selected.clone();
                        draft_asked = false;
                    }
                }
            }
        }
        let continued = self
            .selected_session()
            .filter(|open| !all.iter().any(|s| s.agent.id == open.agent.id))
            .and_then(|open| {
                let next = crate::chat::closed::continued_as(open, &all)?;
                Some((open.agent.id.clone(), next.agent.id.clone()))
            });
        if let Some((open, next)) = continued {
            self.rekey_draft(&open, &next, cx);
            self.sessions = self.open_rows(all);
            self.push_past();
            self.follow(&next, cx);
            return;
        }
        if let Some(pending) = self.pending_session.as_mut() {
            match pending.after_load(&all, now_ms()) {
                Pending::Found(id) => {
                    self.pending_session = None;
                    self.reopen_row(&id, &all);
                    if self.selected.as_deref() != Some(id.as_str()) {
                        self.sessions = self.open_rows(all);
                        self.push_past();
                        self.select(&id, cx);
                        return;
                    }
                }
                Pending::Waiting => {}
                Pending::GaveUp => self.pending_session = None,
            }
        }
        if let Some(pending) = self.pending_ask.clone() {
            match pending.after_load(&all, now_ms()) {
                Pending::Found(id) => {
                    self.pending_ask = None;
                    self.reopen_row(&id, &all);
                    if self.selected.as_deref() != Some(id.as_str()) {
                        self.sessions = self.open_rows(all);
                        self.push_past();
                        self.select(&id, cx);
                        return;
                    }
                }
                Pending::Waiting => {}
                Pending::GaveUp => self.pending_ask = None,
            }
        }
        self.conversation_state(cx, |s| s.markdown.get_mut().reloaded());
        let selected_before = self.selected_session().cloned();
        let folder_before = self.selected_folder();
        let mut conversation_changed = false;
        let mut layout_changed = false;
        if let Some(open) = selected_before.clone() {
            if !all.iter().any(|s| s.agent.id == open.agent.id) && self.stays_open(&open) {
                all.push(open);
            }
        }
        self.sessions = self.open_rows(all);
        self.push_past();
        self.apply_remote_preview(cx);
        conversation_changed |= self.selected_session() != selected_before.as_ref();
        if self.selected == asked {
            let loaded_for = loaded.selected.clone();
            let was = self.selected.take();
            self.selected = if draft_asked || self.remote_preview {
                asked.clone()
            } else {
                loaded.selected
            };
            if let Some(sel) = self.selected.clone() {
                if !self.sessions.iter().any(|s| s.agent.id == sel) {
                    self.selected = crate::chat::sidebar::sections(&self.sessions, self.now_ms)
                        .into_iter()
                        .flat_map(|s| s.rows)
                        .map(|r| r.id)
                        .next();
                    if self.selected.is_some() {
                        self.open_at_end(cx);
                        self.reload_now(cx);
                    }
                }
            }
            if self.selected != was {
                self.open_subagent = None;
                self.show_draft(cx);
            }
            let folder_after = self.selected_folder();
            if selection_moved(
                was.as_deref(),
                self.selected.as_deref(),
                folder_before.as_deref(),
                folder_after.as_deref(),
            ) {
                self.branches_switched(folder_before, cx);
            }
            let agy = self.selected_session().map(|s| s.tool) == Some(Tool::Antigravity);
            let session_changed = self.take_open_at_end(cx);
            conversation_changed |= self.selected != was || session_changed;
            layout_changed |= self.selected != was || session_changed;
            if !agy {
                let content_changed = match &loaded.change {
                    Some((from, change)) if Arc::ptr_eq(from, &self.conversation) => {
                        *change != Change::Same
                    }
                    _ => {
                        !Arc::ptr_eq(&self.conversation, &loaded.conversation)
                            && *self.conversation != *loaded.conversation
                    }
                };
                conversation_changed |= self.loading || content_changed;
                layout_changed |= self.loading || content_changed;
                if conversation_changed {
                    self.follow_content(session_changed, cx);
                }
                self.conversation = loaded.conversation;
                let now = self.conversation.clone();
                if let Some(id) = loaded_for.as_deref() {
                    conversation_changed |= self.hear_claude_picks(id, &now.facts);
                }
                self.parts
                    .conversation
                    .update(cx, |v, _| v.take_change(loaded.change, &now));
                self.loading = false;
            } else if session_changed {
                self.scroll_to_end_now(cx);
            }
            let links = crate::chat::subagent_view::links;
            let others = links(&self.subagents) != links(&loaded.subagents)
                || self.open_subagent.is_some()
                || self.prompt.transcript != loaded.question;
            conversation_changed |= others;
            layout_changed |= others;
            self.subagents = loaded.subagents;
            self.subagent_rows = loaded.subagent_rows;
            self.subagent_counts = loaded.subagent_counts;
            self.worktrees_after_load(cx);
            self.branches_after_load(cx);
            if loaded.partial {
                self.load_again = true;
            } else {
                self.open_pending_child(cx);
            }
            self.fan_shells = loaded.fan_shells;
            self.refresh_shells(0);
            if let Some(open) = self.open_subagent.as_mut() {
                open.apply_shared(&self.subagents, loaded.subagent);
            }
            self.prompt.transcript = loaded.question;
        } else {
            self.load_again = true;
        }
        if std::mem::take(&mut self.load_again) {
            self.start_load(cx);
        }
        self.sync_tools(cx);
        if conversation_changed && !self.selected_working() {
            self.git_ask(crate::chat::git::Why::TurnEnded, cx);
        }
        if layout_changed {
            self.redraw_conversation(cx);
        }
        if conversation_changed {
            cx.notify();
        } else {
            self.redraw_all_but_conversation(cx);
        }
    }

    pub(super) fn reload_now(&mut self, cx: &mut Context<Self>) {
        self.gate.changed();
        self.start_load(cx);
    }

    fn stays_open(&self, session: &Session) -> bool {
        let id = &session.agent.id;
        !self.remote_preview
            && !is_draft(id)
            && !self.source.was_deleted(id)
            && session
                .transcript
                .as_deref()
                .is_none_or(std::path::Path::exists)
    }

    pub(super) fn select(&mut self, id: &str, cx: &mut Context<Self>) {
        self.pending_session = None;
        self.pending_ask = None;
        self.follow(id, cx);
    }

    pub(super) fn follow(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.selected.as_deref() == Some(id) {
            return;
        }
        if let Some(pending) = self.pending_session.as_mut() {
            pending.wait_out_time();
        }
        let before = self.selected_folder();
        self.selected = Some(id.to_owned());
        self.close_git_diff(cx);
        select::clear();
        self.conversation_state(cx, |s| {
            s.sel.borrow_mut().selection.clear();
            s.markdown.get_mut().switched();
        });
        self.mark_used(id);
        self.conversation = Arc::default();
        self.shell_live.reset();
        self.subagents.clear();
        self.subagent_rows.clear();
        self.subagent_counts = Default::default();
        self.more_subagents = 0;
        self.open_groups.clear();
        self.more_under.clear();
        self.shells = Default::default();
        self.fan_shells.clear();
        self.open_subagent = None;
        self.prompt.transcript = None;
        self.loading = !self.first_message_waits(id);
        self.open_at_end(cx);
        self.tools.error = self.tools.edit_notes.remove(id);
        self.tools.picker = None;
        self.tools.agy = None;
        self.tools.agy_fetched = None;
        self.tools.agy_config.clear();
        self.tools.agy_app = false;
        self.tools.notchling = None;
        self.tools.notchling_track.reset(id);
        self.show_draft(cx);
        if self.tools.draft(id).starts_with('/') || self.composer.add_menu {
            self.fetch_slash_commands(id, cx);
        }
        self.start_load(cx);
        self.branches_switched(before, cx);
        self.git_ask(crate::chat::git::Why::Folder, cx);
        cx.notify();
    }

    pub(super) fn tick(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.selected_session() {
            self.source
                .settle_outbox_expired(&session.agent, &self.conversation);
        }
        let generation = self.source.generation();
        if generation != self.seen_generation {
            self.seen_generation = generation;
            self.gate.changed();
            let live = self.source.view();
            self.daemon_note = live.note();
            self.daemon_held = live.holder_words();
            self.sync_tools(cx);
            cx.notify();
        }
        let catalog = self.source.catalog_generation();
        if catalog != self.seen_catalog {
            self.seen_catalog = catalog;
            for tool in CatalogTool::PROVIDERS {
                self.catalog.insert(tool, self.source.catalog(tool));
            }
            cx.notify();
        }
        if crate::chat::activity::clock_due(self.activity_drawn.get(), now_ms())
            || self.ask_clock_due()
        {
            self.redraw_chrome(cx);
        }
        self.outbox_clock(cx);
        if self.expire_claude_picks() {
            cx.notify();
        }
        self.vault_tick(cx);
        self.inbox_tick(cx);
        self.chrome_tick(cx);
        self.reload_tick(cx);
        self.cluster_tick(cx);
        let dot = self.bridge_on();
        if dot != self.phone_dot {
            self.phone_dot = dot;
            self.redraw_chrome(cx);
        }
        let acts = self.acts_in(cx);
        let acting = (acts.acting(), acts.slow());
        if acting != self.acting_shown {
            self.acting_shown = acting;
            self.redraw_chrome(cx);
        }
        if let Some((_, batches)) = &self.watch {
            while batches.try_recv().is_ok() {
                self.gate.changed();
            }
        }
        let selected = self.selected_session();
        let id = selected.map(|s| s.agent.id.clone());
        let outside = selected.and_then(|s| super::tool::adapter(s).unwatched_file(self, s));
        if self.outside.changed(id.as_deref(), outside.as_deref()) {
            self.gate.changed();
        }
        let now = now_ms();
        let redraw = self.conversation_state(cx, |s| {
            let copy_over = s
                .copied
                .as_ref()
                .is_some_and(|(_, at)| !message_meta::copied_shows(*at, now));
            if copy_over {
                s.copied = None;
            }
            copy_over || (s.hovered_message.is_some() && message_meta::stale(s.drawn_ms, now))
        });
        if redraw {
            self.redraw_conversation(cx);
        }
        shell_probe::tick(self, cx);
        shell_live::tick(self, cx);
        let running = opinions::any_running(self, cx);
        let was_running =
            self.conversation_state(cx, |s| std::mem::replace(&mut s.opinions_running, running));
        if running || was_running {
            self.redraw_conversation(cx);
        }
        self.refresh_file(cx);
        if self.repo.wt.minute_due(self.details_visible(), now) {
            self.refresh_details(cx);
        }
        self.git_ask(crate::chat::git::Why::Tick, cx);
        self.git_diff_tick(cx);
        if self.gate.due(now_ms()) {
            self.start_load(cx);
        }
        let now = now_ms();
        if now - self.accounts_polled_ms >= accounts::POLL.as_millis() as i64 {
            self.accounts_polled_ms = now;
            self.poll_accounts(cx);
        }
    }
}

#[cfg(test)]
#[path = "draft_row_tests.rs"]
mod draft_row_tests;
