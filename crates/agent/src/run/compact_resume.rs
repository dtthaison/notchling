use super::compact::estimate;
use super::{joined, kept, Session, INTERRUPTED};
use crate::provider::{Message, Role, ToolCall};
use crate::tools::paths::confine;
use crate::tools::read::FILE_MAX;
use crate::transcript::{text_blocks, Block, Line, ReadReceipt, Record};
use notchling_engine::bridge::net::crypto::{hex, sha256};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

fn message_ids(records: &[Record]) -> impl Iterator<Item = Option<Cow<'_, str>>> {
    let mut results = 0;
    records.iter().map(move |record| match &record.line {
        Line::User { id, .. } => Some(Cow::Borrowed(id.as_str())),
        Line::Assistant { id, turn, .. } => {
            let step = id.strip_prefix('a').and_then(|s| s.parse::<u32>().ok());
            Some(match step {
                Some(step) => Cow::Owned(format!("a{turn}-{step}")),
                None => Cow::Borrowed(id.as_str()),
            })
        }
        Line::ToolResult { id, .. } => {
            results += 1;
            Some(match id {
                Some(id) => Cow::Borrowed(id.as_str()),
                None => Cow::Owned(format!("r{results}")),
            })
        }
        _ => None,
    })
}

fn checkpoint<'a>(
    records: &'a [Record],
    message_ids: &[Option<Cow<'a, str>>],
) -> Option<(usize, usize, &'a str)> {
    let mut ids = HashMap::new();
    let mut latest = None;
    for (index, (record, id)) in records.iter().zip(message_ids).enumerate() {
        if let Some(id) = id {
            ids.insert(id.as_ref(), index);
        }
        match &record.line {
            Line::Assistant { id, .. } => {
                ids.insert(id.as_str(), index);
            }
            Line::Compaction {
                summary,
                up_to,
                upto,
                ..
            } => {
                if let Some(anchor) = up_to
                    .as_ref()
                    .or(upto.as_ref())
                    .and_then(|id| ids.get(id.as_str()))
                {
                    latest = Some((anchor + 1, index + 1, summary.as_str()));
                }
            }
            _ => {}
        }
    }
    latest
}

fn typed_text(record: &Record) -> Option<String> {
    match &record.line {
        Line::User {
            id, text, source, ..
        } if kept::typed(id, source) => Some(text.clone()),
        _ => None,
    }
}

fn last_measurement(records: &[Record], start: usize, model: &str) -> Option<(usize, u64)> {
    let records = &records[start..];
    let answered = |usage: usize| {
        let before = records[..usage].iter().enumerate().rev();
        let mut before = before.filter_map(|(at, record)| match record.line {
            Line::Assistant { .. } => Some(Some(at)),
            Line::Usage { .. } => Some(None),
            _ => None,
        });
        before.next().flatten()
    };
    let mut lines = records.iter().enumerate().rev();
    lines.find_map(|(index, record)| match &record.line {
        Line::Usage {
            input,
            model: served,
            ..
        } if served == model && *input > 0 => Some((start + answered(index)?, *input)),
        _ => None,
    })
}

fn matching_read(
    cwd: &Path,
    roots: &[PathBuf],
    receipt: &ReadReceipt,
) -> Option<(PathBuf, [u8; 32])> {
    let path = confine(cwd, roots, &receipt.path).ok()?;
    if path != Path::new(&receipt.path) {
        return None;
    }
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > FILE_MAX {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(&path)
        .ok()?
        .take(FILE_MAX + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > FILE_MAX {
        return None;
    }
    let hash = sha256(&bytes);
    (hex(&hash) == receipt.hash).then_some((path, hash))
}

impl Session<'_> {
    pub fn resume(&mut self, records: &[Record]) {
        let message_ids: Vec<_> = message_ids(records).collect();
        let (start, measured_from) = match checkpoint(records, &message_ids) {
            Some((start, after_compaction, summary)) => {
                let said: Vec<String> = records[..start].iter().filter_map(typed_text).collect();
                self.history
                    .push_summary(summary, &said, self.config.window);
                (start, after_compaction)
            }
            None => (0, 0),
        };
        self.reached |= records
            .iter()
            .any(|record| matches!(record.line, Line::Assistant { .. }));
        let mut read_receipts = HashMap::new();
        let mut called: HashMap<&str, &str> = HashMap::new();
        let mut pending = Vec::new();
        let mut replay_turn = 0u32;
        let measurement = last_measurement(records, measured_from, &self.config.model);
        self.spills = records
            .iter()
            .filter(|record| matches!(record.line, Line::ToolResult { .. }))
            .count() as u32;
        for (index, (record, id)) in records.iter().zip(message_ids).enumerate() {
            match &record.line {
                Line::TurnStart { turn, .. } => {
                    replay_turn = *turn;
                    self.turn = self.turn.max(*turn);
                }
                Line::Queued { id, .. } => {
                    self.seed_mailbox(id);
                }
                Line::User {
                    id, attachments, ..
                } => {
                    self.observe_attached(attachments);
                    self.seed_mailbox(id);
                    if let Some(turn) = id.strip_prefix('u').and_then(|n| n.parse().ok()) {
                        self.turn = self.turn.max(turn);
                    }
                    if let Some(n) = id.strip_prefix('s').and_then(|n| n.parse::<u32>().ok()) {
                        self.shells = self.shells.max(n);
                    }
                }
                Line::Assistant { turn, blocks, .. } => {
                    self.turn = self.turn.max(*turn);
                    replay_turn = *turn;
                    for block in blocks {
                        if let Block::ToolUse { id, name, input } = block {
                            called.insert(id, name);
                            self.replay_write(name, input);
                        }
                    }
                    self.used_ids
                        .extend(blocks.iter().filter_map(|block| match block {
                            Block::ToolUse { id, .. } => Some(id.clone()),
                            _ => None,
                        }));
                }
                Line::ToolResult {
                    call,
                    content,
                    spill,
                    ..
                } => {
                    let tool = called.get(call.as_str()).copied().unwrap_or_default();
                    let tool = self.own_name(tool);
                    if let Some(full) = spill.as_deref().and_then(|path| self.spilled_text(path)) {
                        self.permissions.observe_from(&tool, &full);
                    }
                    self.permissions.observe_from(&tool, &joined(content));
                }
                Line::Note { kind, text } if kind == crate::auto_review::SPENT_NOTE => {
                    if let Some((calls, tokens)) = crate::auto_review::parse_spent(text) {
                        self.permissions.restore_reviewer_spent(calls, tokens);
                    }
                }
                _ => {}
            }
            if index < start {
                continue;
            }
            let id = id.map(Cow::into_owned);
            match &record.line {
                Line::Compaction { .. } if index + 1 == measured_from => {
                    let dir = self.spill_dir();
                    self.history.drop_old_results(self.turn, &dir);
                    self.fit_kept();
                }
                Line::User {
                    text,
                    attachments,
                    source,
                    ..
                } => {
                    self.close_calls(&mut pending, replay_turn);
                    let mut message = Self::user_message(text, attachments);
                    message.images = self.restore_pictures(attachments);
                    let turn = replay_turn.saturating_add(1);
                    if kept::typed(id.as_deref().unwrap_or_default(), source) {
                        self.history.push_said(message, text, id, turn);
                    } else {
                        self.history.push(message, id, turn);
                    }
                }
                Line::Assistant { blocks, turn, .. } => {
                    self.close_calls(&mut pending, *turn);
                    if let Some((_, input)) =
                        measurement.filter(|(assistant, _)| *assistant == index)
                    {
                        self.history.observe(estimate(&self.request()), input);
                    }
                    let mut message = Message::new(Role::Assistant, &joined(blocks));
                    for block in blocks {
                        if let Block::ToolUse { id, name, input } = block {
                            pending.push((id.clone(), name.eq_ignore_ascii_case("Read")));
                            message.tool_calls.push(ToolCall {
                                id: id.clone(),
                                name: name.clone(),
                                raw_arguments: match input {
                                    Value::String(raw) => raw.clone(),
                                    other => other.to_string(),
                                },
                            });
                        }
                    }
                    self.history.push(message, id, *turn);
                }
                Line::ToolResult {
                    call,
                    content,
                    error,
                    cut,
                    spill,
                    read,
                    ..
                } => {
                    if let Some(position) = pending.iter().position(|(id, _)| id == call) {
                        let (_, was_read) = pending.remove(position);
                        let mut message = Message::tool_result(call, &joined(content));
                        message.images = self.restore_pictures(content);
                        self.history.push_tool(
                            message,
                            id,
                            replay_turn,
                            spill.clone(),
                            cut.unwrap_or(false),
                        );
                        if let Some(receipt) = read.as_ref().filter(|_| was_read && !error) {
                            read_receipts.insert(&receipt.path, receipt);
                        }
                    }
                }
                _ => {}
            }
        }
        self.close_calls(&mut pending, replay_turn);
        let roots = [self.cwd.clone(), self.spill_dir()];
        for receipt in read_receipts.into_values() {
            if let Some((path, hash)) = matching_read(&self.cwd, &roots, receipt) {
                self.files.record_hash(&path, hash);
            }
        }
    }

    fn replay_write(&mut self, name: &str, input: &Value) {
        let Some(class) = self.registry.get(name).map(|tool| tool.class()) else {
            return;
        };
        if !matches!(
            class,
            crate::tools::Class::Edit | crate::tools::Class::Shell
        ) {
            return;
        }
        let parsed;
        let input = match input {
            Value::String(raw) => {
                parsed = serde_json::from_str::<Value>(raw).unwrap_or(Value::Null);
                &parsed
            }
            other => other,
        };
        if class == crate::tools::Class::Shell {
            if let Some(command) = crate::tools::text_of(input, "command") {
                self.permissions.set_folder(self.cwd.clone());
                self.permissions.wrote_by(command);
                self.permissions.tried(command);
            }
            return;
        }
        for key in ["file_path", "path", "notebook_path"] {
            if let Some(path) = crate::tools::text_of(input, key) {
                let path = self.cwd.join(path);
                self.permissions.wrote(&path);
            }
        }
    }

    fn seed_mailbox(&self, id: &str) {
        if let Some(n) = id.strip_prefix('q').and_then(|n| n.parse::<u64>().ok()) {
            self.mailbox.seed(n);
        }
    }

    fn close_calls(&mut self, pending: &mut Vec<(String, bool)>, turn: u32) {
        for (call, _) in pending.drain(..) {
            self.spills += 1;
            let id = format!("r{}", self.spills);
            self.history.push(
                Message::tool_result(&call, INTERRUPTED),
                Some(id.clone()),
                turn,
            );
            self.log(Line::ToolResult {
                call,
                id: Some(id),
                content: text_blocks(INTERRUPTED),
                error: true,
                ms: 0,
                cut: None,
                spill: None,
                read: None,
            });
        }
    }
}
