use super::{Auto, QUOTES, RUNS_UNCOMMITTED, RUNS_WRITTEN};
use crate::auto_hard_ask::SECRET_READ;
use crate::auto_hard_ask::{forms, hard_ask, raw_command_ask, starts_itself, user_decides};
use crate::auto_hard_ask::{mcp_reads, mcp_writes, names_url, MCP_WRITES, RULE_ASKS};
use crate::auto_review::{INPUT_MAX, TOO_LONG};
use crate::auto_shell::{ask_but, INLINE, NOT_PLAIN};
use crate::git_index::runs_unclean;
use crate::inline_code::without_quiet_redirects;
use crate::permission::Request;
use crate::secrets::Masker;
use crate::shell_confined::{self, Place, Run};
use crate::shell_hard;
use crate::shell_loose;
use crate::shell_network;
use crate::shell_paths::system_program;
use crate::shell_reads::only_looks;
use crate::shell_split::behind_as_lines;
use crate::shell_trees::Printed;
use crate::tools::{text_of, Class};
use serde_json::Value;
use std::io::Read;
use std::path::Path;

pub(crate) const FILES_MAX: usize = 4;
pub(crate) const FILES_TEXT_MAX: usize = 48_000;
const PROGRAM_HEAD: usize = 8192;

const MADE_HERE: &str = "not there yet: this command writes it before running it";
const CHANGED_HERE: &str = "this command may change it before running it";
const MISSING: &str = "not there now";
const WRITTEN: &str = "written in this session";
const UNCOMMITTED: &str = "not in Git as it is now";
const FOLDER: &str = "a folder: what runs is one of its files";
const PROGRAM: &str = "a program: its content can't be shown";

#[derive(PartialEq)]
pub struct RunFile {
    pub name: String,
    pub notes: Vec<&'static str>,
    pub text: Option<String>,
}

pub(crate) struct Call<'a> {
    pub req: &'a Request<'a>,
    pub input: &'a Value,
    pub masker: &'a Masker,
    pub named: bool,
    pub secret_read: bool,
    pub confined: bool,
    pub network: bool,
    pub folder_edit: bool,
    pub agreed: bool,
}

#[derive(Default)]
pub(crate) struct Look {
    pub held: Option<String>,
    pub choice: Option<String>,
    pub free: bool,
    pub must_review: bool,
    pub quoted: bool,
    pub inline: bool,
    pub unread: bool,
    pub secret: Option<String>,
    pub files: Vec<RunFile>,
    pub deny_rules: Vec<String>,
}

impl Look {
    fn held(reason: String) -> Look {
        Look {
            held: Some(reason),
            ..Look::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum First {
    Offline,
    Network,
}

enum Content {
    Text(String),
    Folder,
    Program,
}

fn content(path: &Path, room: usize) -> Option<Content> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.is_dir() {
        return Some(Content::Folder);
    }
    if !meta.is_file() {
        return None;
    }
    let most = room.saturating_mul(4).saturating_add(1);
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(most.max(PROGRAM_HEAD) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.iter().take(PROGRAM_HEAD).any(|byte| *byte == 0) {
        return Some(Content::Program);
    }
    let text = String::from_utf8(bytes).ok()?;
    (meta.len() < most as u64 && text.chars().count() <= room).then_some(Content::Text(text))
}

impl Auto {
    fn run_files(
        &self,
        runs: &[Run],
        place: &Place,
        masker: &Masker,
    ) -> Result<Vec<RunFile>, String> {
        let mut files: Vec<RunFile> = Vec::new();
        let mut room = FILES_TEXT_MAX;
        for run in runs {
            let exists = self.tracked.exists(&run.path);
            if !exists && !run.sure && !run.fresh || exists && system_program(&run.path) {
                continue;
            }
            let written = forms(None, &run.path.to_string_lossy())
                .iter()
                .any(|form| self.seen.is_written(form));
            if !run.fresh && !written && self.tracked.clean(&run.path) {
                continue;
            }
            let name = masker.mask(&run.path.display().to_string());
            if files.iter().any(|file| file.name == name) {
                continue;
            }
            let reason = if written {
                RUNS_WRITTEN
            } else {
                RUNS_UNCOMMITTED
            };
            if files.len() >= FILES_MAX || !place.may_show(&run.path) {
                return Err(reason.to_string());
            }
            let mut notes = vec![match (run.fresh, exists, written) {
                (true, false, _) => MADE_HERE,
                (true, true, _) => CHANGED_HERE,
                (false, false, _) => MISSING,
                (false, true, true) => WRITTEN,
                (false, true, false) => UNCOMMITTED,
            }];
            let text = match exists.then(|| content(&run.path, room)) {
                None => None,
                Some(None) => return Err(reason.to_string()),
                Some(Some(Content::Text(text))) => {
                    room = room.saturating_sub(text.chars().count());
                    Some(masker.mask(&text))
                }
                Some(Some(Content::Folder)) => {
                    notes.push(FOLDER);
                    None
                }
                Some(Some(Content::Program)) => {
                    notes.push(PROGRAM);
                    None
                }
            };
            files.push(RunFile { name, notes, text });
        }
        Ok(files)
    }

    fn look_confined(&self, call: &Call) -> Look {
        let tool = call.req.tool;
        let folder = self.folder.as_deref();
        let Some(given) = text_of(call.input, "command") else {
            return Look::held(user_decides(tool, NOT_PLAIN));
        };
        let quiet = without_quiet_redirects(given);
        let raw = raw_command_ask(given);
        let exact = raw.or_else(|| crate::auto_shell::ask(&quiet, folder));
        let Some(steps) = shell_loose::steps(given, folder) else {
            return Look::held(user_decides(tool, exact.unwrap_or(NOT_PLAIN)));
        };
        let place = &self.place;
        let asks = shell_confined::ask(&steps, place);
        if let Some(why) = asks.or_else(|| shell_hard::ask(given, folder)) {
            return Look::held(user_decides(tool, why));
        }
        let runs = shell_confined::runs(&steps, folder);
        let files = match self.run_files(&runs, place, call.masker) {
            Ok(files) => files,
            Err(reason) => return Look::held(reason),
        };
        let inline = steps.iter().any(shell_confined::code_in);
        let printed = Printed::by(&steps, place);
        let plain = raw.is_none() && !inline && files.is_empty();
        let free = plain && only_looks(given, &steps, place, &printed);
        let quoted = !free && self.quotes_command(given);
        Look {
            free,
            must_review: quoted || inline || exact.is_some() || !files.is_empty(),
            quoted,
            inline,
            unread: exact == Some(NOT_PLAIN),
            secret: printed.secret().map(|name| call.masker.mask(&name)),
            files,
            ..Look::default()
        }
    }

    fn look_networked(&self, call: &Call) -> Look {
        let held = |why: &str| Look::held(user_decides(call.req.tool, why));
        let folder = self.folder.as_deref();
        let Some(given) = text_of(call.input, "command") else {
            return held(NOT_PLAIN);
        };
        let quiet = without_quiet_redirects(given);
        let exact = raw_command_ask(given).or_else(|| crate::auto_shell::ask(&quiet, folder));
        if let Some(why) = exact.filter(|why| *why != NOT_PLAIN) {
            return held(why);
        }
        if self.seen.runs_written(&quiet, folder) {
            return Look::held(RUNS_WRITTEN.to_string());
        }
        if runs_unclean(&quiet, folder, self.tracked.as_ref()) {
            return Look::held(RUNS_UNCOMMITTED.to_string());
        }
        let Some(steps) = shell_loose::steps(given, folder) else {
            return held(NOT_PLAIN);
        };
        let place = &self.place;
        let inline = steps.iter().any(shell_confined::code_in);
        let why = shell_confined::ask_online(&steps, place)
            .or_else(|| shell_hard::ask(given, folder))
            .or_else(|| inline.then_some(INLINE))
            .or_else(|| shell_network::ask(&steps))
            .or_else(|| {
                let printed = Printed::by(&steps, place);
                (!printed.no_secret()).then_some(SECRET_READ)
            });
        if let Some(why) = why {
            return held(why);
        }
        let quoted = self.quotes_command(given);
        if quoted && shell_network::acts_on_a_device(&steps) {
            return Look::held(QUOTES.to_string());
        }
        let runs = shell_confined::runs(&steps, folder);
        match self.run_files(&runs, place, call.masker) {
            Err(reason) => return Look::held(reason),
            Ok(files) if files.iter().any(|file| file.notes.contains(&WRITTEN)) => {
                return Look::held(RUNS_WRITTEN.to_string());
            }
            Ok(files) if !files.is_empty() => return Look::held(RUNS_UNCOMMITTED.to_string()),
            Ok(_) => {}
        }
        Look {
            must_review: quoted || exact.is_some(),
            quoted,
            unread: exact.is_some(),
            ..Look::default()
        }
    }

    fn look_server(&self, call: &Call) -> Look {
        let (class, tool) = (call.req.class, call.req.tool);
        let folder = self.folder.as_deref();
        if let Some(why) = hard_ask(class, tool, call.input, false, folder) {
            return Look::held(why);
        }
        let quoted =
            self.seen
                .quotes_from_elsewhere(tool, call.input, folder, self.temp.as_deref());
        let looks = class == Class::McpRead || mcp_reads(tool);
        let choice = if call.agreed {
            None
        } else if class == Class::Mcp && mcp_writes(tool) {
            Some(user_decides(tool, MCP_WRITES))
        } else if quoted && (!looks || names_url(call.input)) {
            Some(QUOTES.to_string())
        } else {
            None
        };
        Look {
            choice,
            must_review: quoted,
            quoted,
            ..Look::default()
        }
    }

    fn look_plain(&self, call: &Call) -> Look {
        let (class, tool) = (call.req.class, call.req.tool);
        let folder = self.folder.as_deref();
        let given = text_of(call.input, "command").filter(|_| class == Class::Shell);
        let fetch = class == Class::WebFetch;
        let quoted = match given {
            Some(command) => self.quotes_command(command),
            None if fetch => self.quotes_fetch(call.input, true),
            None => !matches!(class, Class::Read | Class::Free) && self.quotes(call.input),
        };
        let command = given.map(without_quiet_redirects);
        let command = command.as_deref();
        let query = fetch
            && text_of(call.input, "url")
                .and_then(|url| url.split('#').next())
                .is_some_and(|url| url.contains('?'));
        let link = if query {
            self.seen.listed_by_page(call.input)
        } else {
            let known_page = fetch && self.seen.returned_url(call.input);
            let web_only = fetch && quoted && !self.quotes_fetch(call.input, false);
            let remembered = given.is_some_and(|command| self.seen.ran_before(command));
            known_page || web_only || remembered
        };
        if quoted && !call.folder_edit && !link {
            return Look::held(QUOTES.to_string());
        }
        if command.is_some_and(|c| self.seen.runs_written(c, folder)) {
            return Look::held(RUNS_WRITTEN.to_string());
        }
        if let Some(why) = given.and_then(raw_command_ask) {
            return Look::held(user_decides(tool, why));
        }
        let plain = command.map(|c| serde_json::json!({ "command": c }));
        let input = plain.as_ref().unwrap_or(call.input);
        if let Some(why) = hard_ask(class, tool, input, call.secret_read, folder) {
            return Look::held(why);
        }
        if command.is_some_and(|c| runs_unclean(c, folder, self.tracked.as_ref())) {
            return Look::held(RUNS_UNCOMMITTED.to_string());
        }
        let starts = call.folder_edit && starts_itself(folder, call.input);
        Look {
            free: call.folder_edit && !starts,
            must_review: quoted && link,
            quoted,
            ..Look::default()
        }
    }

    pub fn unchanged(&self, call: &Call, judged: &Look) -> bool {
        let now = self.look(call);
        now.held.is_none() && now.files == judged.files
    }

    pub fn sandbox_first(&self, call: &Call, command: &str) -> Option<First> {
        if self.seen.was_tried(command) {
            return None;
        }
        let folder = self.folder.as_deref();
        let inline = user_decides(call.req.tool, INLINE);
        let quiet = behind_as_lines(&without_quiet_redirects(command));
        let held = self.look(call).held?;
        let (first, skipped) = if held == QUOTES {
            (First::Network, None)
        } else if held == RUNS_WRITTEN || held == RUNS_UNCOMMITTED || held == inline {
            (First::Offline, Some(INLINE))
        } else {
            return None;
        };
        let network = first == First::Network;
        let only_network = || {
            shell_loose::steps(command, folder)
                .is_some_and(|steps| shell_network::is_all_it_needs(&steps, &self.place))
        };
        let fits = raw_command_ask(command).is_none()
            && !shell_hard::names_guarded(command, folder)
            && ask_but(&quiet, folder, skipped).is_none()
            && (!network || only_network())
            && self
                .look(&Call {
                    confined: !network,
                    network,
                    ..*call
                })
                .held
                .is_none();
        fits.then_some(first)
    }

    pub fn look(&self, call: &Call) -> Look {
        if call.named {
            return Look::held(RULE_ASKS.to_string());
        }
        let long = |command: &str| command.chars().count() > INPUT_MAX;
        let command = text_of(call.input, "command").filter(|_| call.req.class == Class::Shell);
        if command.is_some_and(long) {
            return Look::held(TOO_LONG.to_string());
        }
        match call.req.class {
            Class::Shell if call.network => self.look_networked(call),
            Class::Shell if call.confined => self.look_confined(call),
            Class::Mcp | Class::McpRead => self.look_server(call),
            _ => self.look_plain(call),
        }
    }
}
